// @vitest-environment jsdom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { version } from "../../package.json";
import { CONTRACT_VERSION, checkContractVersion } from "./version";
import { ContractVersionNotice } from "./ContractVersionNotice";
import { GeoProvider, resetContractVersionCheck } from "./provider";

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});

const jsonRes = (b: unknown, status = 200) =>
  new Response(JSON.stringify(b), { status, headers: { "content-type": "application/json" } });
const flush = () => act(async () => { await new Promise((r) => setTimeout(r, 0)); });
const versionCalls = (f: ReturnType<typeof vi.fn>) =>
  f.mock.calls.filter((c) => String(c[0]).endsWith("/v1/version"));

const versionAnswer = (contract: string) =>
  vi.fn(async (input: RequestInfo | URL) => {
    if (String(input).endsWith("/v1/version")) {
      return jsonRes({ version: "9.9.9", git_sha: "abc", contract_version: contract });
    }
    return jsonRes({});
  });

let host: HTMLDivElement | undefined;
let root: ReturnType<typeof createRoot> | undefined;
afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  host = undefined;
  root = undefined;
  vi.restoreAllMocks();
});
beforeEach(() => resetContractVersionCheck());

function mount(node: React.ReactElement) {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  act(() => root!.render(node));
  return host;
}

describe("contract version constant", () => {
  it("is the major.minor of the package version", () => {
    expect(CONTRACT_VERSION).toBe(version.split(".").slice(0, 2).join("."));
  });

  it("compares by major.minor only", () => {
    const same = checkContractVersion(`${CONTRACT_VERSION}.7`);
    expect(same.compatible).toBe(true);
    const other = checkContractVersion("99.0.0");
    expect(other).toEqual({ compatible: false, server: "99.0", expected: CONTRACT_VERSION });
  });
});

describe("GeoProvider contract check", () => {
  it("calls /v1/version and stays quiet on a match", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const f = versionAnswer(CONTRACT_VERSION);
    mount(createElement(GeoProvider, { endpoint: "http://v.test", fetch: f as never },
      createElement(ContractVersionNotice)));
    await flush();
    expect(versionCalls(f)).toHaveLength(1);
    expect(host!.querySelector('[data-testid="contract-version-notice"]')).toBeNull();
    expect(warn).not.toHaveBeenCalled();
  });

  it("warns and shows the notice on a mismatch", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const f = versionAnswer("99.0");
    mount(createElement(GeoProvider, { endpoint: "http://m.test", fetch: f as never },
      createElement(ContractVersionNotice)));
    await flush();
    const notice = host!.querySelector('[data-testid="contract-version-notice"]');
    expect(notice?.textContent).toBe(
      `This map server speaks contract 99.0; this package expects ${CONTRACT_VERSION}.`,
    );
    expect(warn).toHaveBeenCalledTimes(1);
  });

  it("warns once per endpoint across two providers, with one /v1/version call", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const f = versionAnswer("99.0");
    mount(createElement("div", null,
      createElement(GeoProvider, { endpoint: "http://once.test", fetch: f as never },
        createElement(ContractVersionNotice)),
      createElement(GeoProvider, { endpoint: "http://once.test", fetch: f as never },
        createElement(ContractVersionNotice))));
    await flush();
    expect(versionCalls(f)).toHaveLength(1);
    expect(warn).toHaveBeenCalledTimes(1);
    expect(host!.querySelectorAll('[data-testid="contract-version-notice"]')).toHaveLength(2);
  });

  it("stays silent when the call fails", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const f = vi.fn(async () => jsonRes({ error: { code: "unauthorized", message: "no" } }, 401));
    mount(createElement(GeoProvider, { endpoint: "http://fail.test", fetch: f as never },
      createElement(ContractVersionNotice)));
    await flush();
    expect(versionCalls(f)).toHaveLength(1);
    expect(host!.querySelector('[data-testid="contract-version-notice"]')).toBeNull();
    expect(warn).not.toHaveBeenCalled();
  });

  it("checks again in a later provider after a failed call", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const fail = vi.fn(async () => jsonRes({ error: { code: "unauthorized", message: "no" } }, 401));
    mount(createElement(GeoProvider, { endpoint: "http://retry.test", fetch: fail as never },
      createElement(ContractVersionNotice)));
    await flush();
    act(() => root?.unmount());
    host?.remove();
    root = undefined;

    const f = versionAnswer("99.0");
    mount(createElement(GeoProvider, { endpoint: "http://retry.test", fetch: f as never },
      createElement(ContractVersionNotice)));
    await flush();
    expect(versionCalls(f)).toHaveLength(1);
    expect(host!.querySelector('[data-testid="contract-version-notice"]')).not.toBeNull();
  });

  it("clears the notice when the endpoint changes", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const f = vi.fn(async (input: RequestInfo | URL) => {
      if (String(input).startsWith("http://old.test")) {
        return jsonRes({ version: "9.9.9", git_sha: "abc", contract_version: "99.0" });
      }
      return jsonRes({ error: { code: "unauthorized", message: "no" } }, 401);
    });
    const tree = (endpoint: string) =>
      createElement(GeoProvider, { endpoint, fetch: f as never }, createElement(ContractVersionNotice));
    mount(tree("http://old.test"));
    await flush();
    expect(host!.querySelector('[data-testid="contract-version-notice"]')).not.toBeNull();
    act(() => root!.render(tree("http://new.test")));
    await flush();
    expect(host!.querySelector('[data-testid="contract-version-notice"]')).toBeNull();
  });
});
