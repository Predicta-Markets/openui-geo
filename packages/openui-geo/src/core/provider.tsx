import {
  createContext,
  createElement,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { RequestCache } from "./cache";
import { createGeoClient, type GeoClient, type GeoClientOptions } from "./client";
import { checkContractVersion } from "./version";

export interface GeoProviderProps {
  endpoint: string;
  token?: string;
  getToken?: GeoClientOptions["getToken"];
  fetch?: typeof fetch;
  children?: ReactNode;
}

/** A server whose contract major.minor differs from this package's. */
export interface ContractMismatch {
  server: string;
  expected: string;
}

const GeoContext = createContext<GeoClient | null>(null);
const MismatchContext = createContext<ContractMismatch | null>(null);

// One `/v1/version` check per endpoint for the whole page, not one per provider. The promise is
// stored so providers mounted together share one call. A failed call resolves to no mismatch.
const versionChecks = new Map<string, Promise<ContractMismatch | null>>();

function checkEndpointOnce(client: GeoClient): Promise<ContractMismatch | null> {
  let check = versionChecks.get(client.endpoint);
  if (!check) {
    check = client.getVersion().then(
      (info) => {
        const result = checkContractVersion(info.contract_version);
        if (result.compatible) return null;
        console.warn(
          `${client.endpoint} speaks contract ${result.server}, but @predicta-markets/openui-geo expects ${result.expected}. Update the server or the package.`,
        );
        return { server: result.server, expected: result.expected };
      },
    ).catch(() => {
      // A failed check is silent and not kept, so a later provider for this endpoint tries again.
      versionChecks.delete(client.endpoint);
      return null;
    });
    versionChecks.set(client.endpoint, check);
  }
  return check;
}

/** Clears the per-endpoint version check. For tests only; not exported from the package index. */
export function resetContractVersionCheck(): void {
  versionChecks.clear();
}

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

  const [mismatch, setMismatch] = useState<ContractMismatch | null>(null);
  useEffect(() => {
    let active = true;
    // A new endpoint starts with no notice; the old endpoint's result must not stay up.
    setMismatch(null);
    checkEndpointOnce(client).then((m) => {
      if (active) setMismatch(m);
    });
    return () => {
      active = false;
    };
  }, [client]);

  useEffect(() => () => client.clearCache(), [client]);

  return createElement(
    GeoContext.Provider,
    { value: client },
    createElement(MismatchContext.Provider, { value: mismatch }, children),
  );
}

export function useGeoClient(): GeoClient {
  const c = useContext(GeoContext);
  if (!c) throw new Error("useGeoClient must be used inside <GeoProvider>");
  return c;
}

/** The server's contract mismatch, or null when it matches or the check did not get an answer. */
export function useContractMismatch(): ContractMismatch | null {
  return useContext(MismatchContext);
}
