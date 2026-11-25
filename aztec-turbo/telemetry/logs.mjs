// Reads pod A's sequencer.log and prover.log: the whole history at start, then new lines as they are appended.
// Log lines carry a local time of day and no date; history gets dates from the sequencer's own clock reading
// (`nowSeconds` in its "Preparing checkpoint proposal" lines) or, failing that, the file's modification time.
import { closeSync, openSync, readSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { classify, parseLine } from './parse.mjs';

const DAY = 86_400_000;
const QUARTER_HOUR = 900_000;
const CHUNK = 8 << 20;

/** The log files the provider reads, with the name of their source. */
export const SOURCES = [
  { src: 'sequencer', file: 'sequencer.log' },
  { src: 'prover', file: 'prover.log' },
];

/**
 * Turns text chunks into events. Keeps the incomplete last line between chunks and counts midnights: a time of day
 * that falls back by more than 6 hours starts a new day.
 */
export class FileScanner {
  constructor() {
    this.carry = '';
    this.prevTod = null;
    this.day = 0;
    this.firstRel = null;
    this.lastRel = null;
    this.anchor = null;
  }

  /**
   * @param {string} text
   * @returns {{rel: number, tod: number, event: object}[]} `rel` is ms since local midnight of the file's first day.
   */
  feed(text) {
    const lines = (this.carry + text).split('\n');
    this.carry = lines.pop();
    const out = [];
    for (const raw of lines) {
      const line = raw.endsWith('\r') ? raw.slice(0, -1) : raw;
      const entry = parseLine(line);
      if (!entry) continue;
      if (this.prevTod !== null && entry.tod < this.prevTod - DAY / 4) this.day++;
      this.prevTod = entry.tod;
      const rel = this.day * DAY + entry.tod;
      this.firstRel ??= rel;
      this.lastRel = rel;
      const event = classify(entry);
      if (!event) continue;
      if (event.type === 'prepare' && event.nowSeconds !== null && this.anchor === null) {
        this.anchor = { rel, abs: event.nowSeconds * 1000 };
      }
      out.push({ rel, tod: entry.tod, event });
    }
    return out;
  }
}

/** Reads `path` from `offset` to the end in chunks. Returns `{text, offset}`; text is empty for a missing file. */
function readTail(path, offset, onChunk) {
  let fd;
  try {
    fd = openSync(path, 'r');
  } catch {
    return offset;
  }
  try {
    const size = statSync(path).size;
    const buf = Buffer.alloc(Math.min(CHUNK, Math.max(size - offset, 1)));
    let leftover = Buffer.alloc(0);
    while (offset < size) {
      const n = readSync(fd, buf, 0, Math.min(buf.length, size - offset), offset);
      if (n <= 0) break;
      offset += n;
      let chunk = Buffer.concat([leftover, buf.subarray(0, n)]);
      // Cut at the last newline so a multi-byte character is never split between chunks.
      const cut = chunk.lastIndexOf(10);
      if (cut === -1) {
        leftover = chunk;
        continue;
      }
      leftover = Buffer.from(chunk.subarray(cut + 1));
      chunk = chunk.subarray(0, cut + 1);
      onChunk(chunk.toString('utf8'));
    }
    if (leftover.length) {
      // An unterminated tail: hand it back by rewinding, so the next read sees it complete.
      offset -= leftover.length;
    }
  } finally {
    closeSync(fd);
  }
  return offset;
}

/**
 * A growing log file. `poll` returns the events appended since the last call and says when the file shrank or was
 * replaced (`pod_a.sh reset` truncates it).
 */
export class LogFile {
  constructor(path, src) {
    this.path = path;
    this.src = src;
    this.scanner = new FileScanner();
    this.offset = 0;
    this.ino = null;
  }

  /** @returns {{events: object[], truncated: boolean}} */
  poll() {
    let st;
    try {
      st = statSync(this.path);
    } catch {
      const truncated = this.offset > 0;
      this.offset = 0;
      this.ino = null;
      return { events: [], truncated };
    }
    if (st.size < this.offset || (this.ino !== null && st.ino !== this.ino)) {
      this.ino = st.ino;
      this.offset = 0;
      return { events: [], truncated: true };
    }
    this.ino = st.ino;
    const events = [];
    this.offset = readTail(this.path, this.offset, (text) => {
      for (const e of this.scanner.feed(text)) events.push({ ...e, src: this.src });
    });
    return { events, truncated: false };
  }

  mtimeMs() {
    try {
      return statSync(this.path).mtimeMs;
    } catch {
      return null;
    }
  }
}

/** Opens both logs of a data dir. */
export function openLogs(dataDir) {
  return SOURCES.map(({ src, file }) => new LogFile(join(dataDir, 'logs', file), src));
}

/**
 * Gives the events of freshly read logs their absolute times and merges them in time order.
 * @param {LogFile[]} logs Logs just read from their start (`poll` returned everything).
 * @param {{src: string, rel: number, event: object}[][]} perFile Their events.
 * @returns {{src: string, abs: number, event: object}[]}
 */
export function resolveHistory(logs, perFile) {
  const tzMs = -new Date().getTimezoneOffset() * 60_000;
  const anchored = logs.find((l) => l.scanner.anchor);
  let anchorAbs = null;
  let seqBase = null;
  if (anchored) {
    const a = anchored.scanner.anchor;
    seqBase = Math.round((a.abs - a.rel) / QUARTER_HOUR) * QUARTER_HOUR;
    anchorAbs = a.abs;
  }
  const merged = [];
  logs.forEach((log, i) => {
    const sc = log.scanner;
    if (sc.lastRel === null) return;
    let base;
    if (anchored === log) {
      base = seqBase;
    } else if (seqBase !== null) {
      const k = Math.round((anchorAbs - (seqBase + sc.firstRel)) / DAY);
      base = seqBase + k * DAY;
    } else {
      const mtime = log.mtimeMs() ?? Date.now();
      base = Math.floor((mtime + tzMs + 300_000 - sc.lastRel) / DAY) * DAY - tzMs;
    }
    for (const e of perFile[i]) merged.push({ src: e.src, abs: base + e.rel, event: e.event });
  });
  return merged.map((e, order) => ({ ...e, order })).sort((a, b) => a.abs - b.abs || a.order - b.order);
}

/**
 * Reads both logs from the start.
 * @param {string} dataDir
 * @returns {{logs: LogFile[], events: {src: string, abs: number, event: object}[]}} The logs stay positioned at the
 *   end of what was read, ready for `poll`.
 */
export function readHistory(dataDir) {
  const logs = openLogs(dataDir);
  const perFile = logs.map((l) => l.poll().events);
  return { logs, events: resolveHistory(logs, perFile) };
}
