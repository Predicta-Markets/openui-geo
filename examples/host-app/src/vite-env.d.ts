/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** geo-server base URL for the eval render page (`/eval/`). Optional; defaults to http://localhost:8080. */
  readonly VITE_GEO_SERVER_URL?: string;
  /** The host's bearer token for geo-server, for the eval render page. Optional. */
  readonly VITE_GEO_SERVER_TOKEN?: string;
}
