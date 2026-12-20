/**
 * Builds URLs for the tollway-service HTTP API. The service base URL is
 * read from `SERVICE_URL` (server-only); it is never sent to the browser.
 *
 * Default: http://localhost:8787, the port `tollway-service` listens on in
 * docker-compose.yml.
 */

export function serviceBaseUrl(): string {
  return (process.env.SERVICE_URL ?? "http://localhost:8787").replace(/\/$/, "");
}

/** Full URL for the SSE events stream, with an optional type filter. */
export function serviceStreamUrl(types?: string | null): string {
  const base = `${serviceBaseUrl()}/v1/events/stream`;
  if (types && types.trim().length > 0) {
    return `${base}?types=${encodeURIComponent(types)}`;
  }
  return base;
}
