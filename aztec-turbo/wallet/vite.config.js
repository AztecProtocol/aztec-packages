import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { readFileSync } from 'node:fs';

const here = dirname(fileURLToPath(import.meta.url));

// sqlite-wasm starts this file as a worker next to its own worker script; rollup never sees it, so without it
// the OPFS stores fail to load and fall back to memory.
const opfsAsyncProxy = resolve(
  here,
  '../../labs/yarn-project/node_modules/@sqlite.org/sqlite-wasm/sqlite-wasm/jswasm/sqlite3-opfs-async-proxy.js',
);
const emitOpfsAsyncProxy = {
  name: 'emit-sqlite-opfs-async-proxy',
  generateBundle() {
    this.emitFile({ type: 'asset', fileName: 'assets/sqlite3-opfs-async-proxy.js', source: readFileSync(opfsAsyncProxy) });
  },
};

export default {
  root: here,
  plugins: [emitOpfsAsyncProxy],
  base: './',
  // Same flags as labs/playground: the code reads process.env at runtime, and bb.js picks its wasm from BB_WASM_PATH.
  define: { 'process.env': JSON.stringify({ LOG_LEVEL: process.env.LOG_LEVEL }) },
  worker: { format: 'es' },
  build: {
    outDir: resolve(here, '../web/wallet'),
    emptyOutDir: true,
    target: 'es2022',
    chunkSizeWarningLimit: 30000,
    // Not `build.lib`: library mode inlines every asset, wasm included, as base64.
    rollupOptions: {
      input: { 'turbo-wallet': resolve(here, 'src/index.js') },
      preserveEntrySignatures: 'strict',
      output: {
        entryFileNames: '[name].js',
        chunkFileNames: 'chunks/[name]-[hash].js',
        assetFileNames: 'assets/[name]-[hash][extname]',
      },
    },
  },
};
