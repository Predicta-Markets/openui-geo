/** Trim, collapse whitespace outside quotes and strip trailing semicolons.
 * Quoted strings ('..') and identifiers (".."), are left untouched; case is kept. */
export function normaliseSql(sql: string): string {
  let out = "";
  let i = 0;
  let pendingSpace = false;
  while (i < sql.length) {
    const ch = sql.charAt(i);
    if (ch === "'" || ch === '"') {
      let j = i + 1;
      while (j < sql.length) {
        if (sql[j] === ch) {
          if (sql[j + 1] === ch) j += 2;
          else break;
        } else j++;
      }
      if (pendingSpace && out) out += " ";
      pendingSpace = false;
      out += sql.slice(i, j + 1);
      i = j + 1;
    } else if (/\s/.test(ch)) {
      pendingSpace = true;
      i++;
    } else {
      if (pendingSpace && out) out += " ";
      pendingSpace = false;
      out += ch;
      i++;
    }
  }
  return out.replace(/(?:\s*;)+\s*$/, "");
}

export function queryKey(sql: string, datasets: readonly string[]): string {
  return JSON.stringify([normaliseSql(sql), [...new Set(datasets)].sort()]);
}
