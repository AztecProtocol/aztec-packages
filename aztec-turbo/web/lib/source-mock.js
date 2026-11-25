// The source interface over a mock network (see source-live.js): status is `open` from the start.
import { createFeed } from './source-live.js';

/**
 * @param {{network: ReturnType<import('./mock-network.js').createMockNetwork>}} options
 * @returns {{subscribe: (listener: (state: object, meta: object) => void) => () => void, close: () => void,
 *   getState: () => object, getMeta: () => object}}
 */
export function createMockSource({ network }) {
  const feed = createFeed('mock');
  const unsubscribe = network.subscribe(({ event, data }) => feed.ingest(event, data));
  return {
    getState: feed.getState,
    getMeta: feed.getMeta,
    subscribe: feed.subscribe,
    close() {
      unsubscribe();
      feed.clear();
    },
  };
}
