// A named import, so the bundle keeps only the version and not the rest of package.json.
import { version } from "../../package.json";

/**
 * The contract version this package expects: the package version's major.minor. It is derived
 * from package.json when the package is built or tested, so it cannot drift from the version
 * that is published. geo-server reports the same value at `/v1/version` (`contract_version`).
 */
export const CONTRACT_VERSION: string = version.split(".").slice(0, 2).join(".");

export interface ContractVersionCheck {
  /** True when the server's major.minor equals this package's. */
  compatible: boolean;
  /** The server's contract version, major.minor. */
  server: string;
  /** The contract version this package expects. */
  expected: string;
}

/** Compares the server's contract version with this package's, by major.minor only. */
export function checkContractVersion(serverVersion: string): ContractVersionCheck {
  const server = serverVersion.split(".").slice(0, 2).join(".");
  return { compatible: server === CONTRACT_VERSION, server, expected: CONTRACT_VERSION };
}
