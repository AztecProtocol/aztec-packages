// Registers the docs WebMCP tools once per page load (src/utils/webmcp.mjs). Docusaurus also evaluates
// client modules while rendering on the server, where there is no document.
import { modelContextOf, registerDocsTools } from "../utils/webmcp.mjs";

if (typeof document !== "undefined") {
  const modelContext = modelContextOf(document, navigator);
  if (modelContext) registerDocsTools(modelContext, { origin: window.location.origin, fetchImpl: window.fetch.bind(window) });
}
