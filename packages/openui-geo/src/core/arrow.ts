import type { ColumnarResult } from "./api-types";
import { GeoError } from "./errors";

/** Decode an Arrow IPC stream into column arrays. apache-arrow loads only here. */
export async function decodeArrow(buf: ArrayBuffer): Promise<ColumnarResult> {
  try {
    const { tableFromIPC } = await import("apache-arrow");
    const table = tableFromIPC(new Uint8Array(buf));
    const columns: Record<string, ArrayLike<unknown>> = {};
    for (const field of table.schema.fields) {
      const col = table.getChild(field.name);
      if (col) columns[field.name] = col.toArray() as ArrayLike<unknown>;
    }
    return { columns, numRows: table.numRows };
  } catch (e) {
    throw new GeoError("invalid_response", `Could not decode Arrow response: ${(e as Error).message}`);
  }
}
