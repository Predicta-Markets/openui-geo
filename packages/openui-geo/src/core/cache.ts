/** Shares one in-flight promise per key, keeps successes, drops failures. */
export class RequestCache {
  private entries = new Map<string, Promise<unknown>>();

  constructor(private readonly endpoint: string) {}

  get<T>(kind: string, key: string, load: () => Promise<T>): Promise<T> {
    const k = `${this.endpoint}\n${kind}\n${key}`;
    const hit = this.entries.get(k);
    if (hit) return hit as Promise<T>;
    const p = load().catch((e) => {
      if (this.entries.get(k) === p) this.entries.delete(k);
      throw e;
    });
    this.entries.set(k, p);
    return p;
  }

  clear(): void {
    this.entries.clear();
  }
}
