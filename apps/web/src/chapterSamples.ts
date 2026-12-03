import moduleBytes from "./generated/chapterWasm.ts";

type Reader = {
  memory: WebAssembly.Memory;
  reserve(length: number): number;
  data(): number;
  plan(sizes: number, runs: number, times: number, wide: number, limit: number): number;
  decode_title(): number;
};
let module: Promise<WebAssembly.Module> | undefined;
export async function chapterReader() {
  module ??= WebAssembly.compile(Uint8Array.from(atob(moduleBytes), char => char.charCodeAt(0)));
  // Each import releases its linear memory when it finishes, including unusually large tables.
  const wasm = (await WebAssembly.instantiate(await module)).exports as Reader;
  return {
    samples: (sizes: Uint8Array, runs: Uint8Array, times: Uint8Array, offsets: Uint8Array, wide: boolean, limit: number) =>
      chapterSamples(wasm, sizes, runs, times, offsets, wide, limit),
    title: (bytes: Uint8Array) => chapterTitle(wasm, bytes)
  };
}

function chapterSamples(wasm: Reader, sizes: Uint8Array, runs: Uint8Array, times: Uint8Array, offsets: Uint8Array, wide: boolean, limit: number) {
  let at = wasm.reserve(sizes.length + runs.length + times.length + offsets.length);
  const input = new Uint8Array(wasm.memory.buffer);
  for (const table of [sizes, runs, times, offsets]) {
    input.set(table, at);
    at += table.length;
  }
  const count = wasm.plan(sizes.length, runs.length, times.length, Number(wide), limit);
  const view = new DataView(wasm.memory.buffer, wasm.data());
  const samples = [];
  for (let i = 0; i < count; i++) {
    const offset = Number(view.getBigUint64(i * 20, true));
    const startTicks = Number(view.getBigUint64(i * 20 + 8, true));
    if (!Number.isSafeInteger(offset) || !Number.isSafeInteger(startTicks)) return [];
    samples.push({ offset, startTicks, size: view.getUint32(i * 20 + 16, true) });
  }
  return samples;
}

function chapterTitle(wasm: Reader, bytes: Uint8Array) {
  const at = wasm.reserve(bytes.length);
  new Uint8Array(wasm.memory.buffer, at, bytes.length).set(bytes);
  const length = wasm.decode_title();
  return length < 0 ? null : new TextDecoder().decode(new Uint8Array(wasm.memory.buffer, wasm.data(), length));
}
