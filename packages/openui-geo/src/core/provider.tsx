import { createContext, createElement, useContext, useEffect, useMemo, useRef, type ReactNode } from "react";
import { RequestCache } from "./cache";
import { createGeoClient, type GeoClient, type GeoClientOptions } from "./client";

export interface GeoProviderProps {
  endpoint: string;
  token?: string;
  getToken?: GeoClientOptions["getToken"];
  fetch?: typeof fetch;
  children?: ReactNode;
}

const GeoContext = createContext<GeoClient | null>(null);

export function GeoProvider({ endpoint, token, getToken, fetch: fetchImpl, children }: GeoProviderProps) {
  // Auth and fetch are read through a ref so changing them keeps the cache.
  const live = useRef({ token, getToken, fetch: fetchImpl });
  live.current = { token, getToken, fetch: fetchImpl };

  const client = useMemo(
    () =>
      createGeoClient({
        endpoint,
        cache: new RequestCache(endpoint),
        getToken: () => (live.current.getToken ? live.current.getToken() : live.current.token),
        fetch: (input, init) => (live.current.fetch ?? globalThis.fetch)(input, init),
      }),
    [endpoint],
  );

  useEffect(() => () => client.clearCache(), [client]);

  return createElement(GeoContext.Provider, { value: client }, children);
}

export function useGeoClient(): GeoClient {
  const c = useContext(GeoContext);
  if (!c) throw new Error("useGeoClient must be used inside <GeoProvider>");
  return c;
}
