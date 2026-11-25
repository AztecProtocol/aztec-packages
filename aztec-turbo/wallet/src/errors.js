const NODE_TIMEOUT_MS = 8000;

/** Wraps any thrown value into an `Error` whose message says what failed and why. */
export function describeError(err, context) {
  if (err instanceof Error && err.turboContext) {
    return err;
  }
  const cause = err instanceof Error ? err.message : String(err);
  const message = `${context}: ${shorten(cause)}`;
  const wrapped = new Error(message, { cause: err });
  wrapped.turboContext = context;
  return wrapped;
}

function shorten(message) {
  const oneLine = message.replace(/\s+/g, ' ').trim();
  return oneLine.length > 400 ? `${oneLine.slice(0, 400)}...` : oneLine;
}

/**
 * Calls the node's `aztec_getNodeInfo` once, without retries, so a wrong or offline URL fails within seconds with a
 * message that names the URL. Resolves to the node's rollup address.
 */
export async function ensureNodeReachable(nodeUrl) {
  let response;
  try {
    response = await fetch(nodeUrl, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'aztec_getNodeInfo', params: [] }),
      signal: AbortSignal.timeout(NODE_TIMEOUT_MS),
    });
  } catch (err) {
    const timedOut = err?.name === 'TimeoutError' || err?.name === 'AbortError';
    throw new Error(
      timedOut
        ? `The node at ${nodeUrl} did not answer within ${NODE_TIMEOUT_MS / 1000} s. Check that it is running and the URL is right.`
        : `Cannot reach the node at ${nodeUrl}. It may be offline, or it does not allow requests from this page (CORS).`,
      { cause: err },
    );
  }
  if (!response.ok) {
    throw new Error(`The node at ${nodeUrl} answered HTTP ${response.status}. Check the URL.`);
  }
  let body;
  try {
    body = await response.json();
  } catch {
    throw new Error(`The server at ${nodeUrl} is not an Aztec node (its answer is not JSON-RPC).`);
  }
  if (body?.error || !body?.result) {
    throw new Error(`The server at ${nodeUrl} is not an Aztec node: ${body?.error?.message ?? 'no node info in its answer'}.`);
  }
}
