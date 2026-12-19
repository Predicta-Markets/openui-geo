import type { CSSProperties } from "react";
import { useContractMismatch } from "./provider";

const box: CSSProperties = {
  fontFamily: "Inter, system-ui, sans-serif",
  fontSize: 13,
  color: "#92400e",
  background: "#fffbeb",
  border: "1px solid #fcd34d",
  borderRadius: 8,
  padding: "8px 12px",
};

/** Shows when the server's contract major.minor differs from this package's. Renders nothing otherwise. */
export function ContractVersionNotice() {
  const mismatch = useContractMismatch();
  if (!mismatch) return null;
  return (
    <div role="status" data-testid="contract-version-notice" style={box}>
      This map server speaks contract {mismatch.server}; this package expects {mismatch.expected}.
    </div>
  );
}
