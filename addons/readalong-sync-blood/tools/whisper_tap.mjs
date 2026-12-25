// whisper_tap.mjs MODEL.bin SOUND.wav OUT_DIR   What whisper.cpp, as echogarden calls it, makes of the first 30 seconds:
// the scores after the start token (NAME.first), after the start of a transcript (NAME.start) and after one more token
// (NAME.next), with the cross attention of each (.att). Little-endian 32-bit floats.
import fs from 'node:fs'; import path from 'node:path';
const add = '/srv/operalibre-app/addons/readalong-sync/node_modules';
const { WhisperCppContext, WhisperAlignmentHeadsPreset } = await import(`${add}/@echogarden/whisper.cpp-binding/dist/exports/WhisperCppContext.js`);
const [model, sound, out] = process.argv.slice(2); const id = path.basename(model).slice(5, -4); const english = id.endsWith('.en');
const wav = fs.readFileSync(sound); const pcm = new Int16Array(wav.buffer.slice(wav.byteOffset + 44, wav.byteOffset + 44 + (wav.length - 44 & ~1)));
const samples = Float32Array.from(pcm, (x) => x / 32768).subarray(0, 480000);
const c = new WhisperCppContext(); const layers = { tiny: 4, base: 6, small: 12 }[id.replace('.en', '')];
await c.initialize({ libFilePath: `${process.env.HOME}/.local/share/echogarden/packages/whisper.cpp-lib-linux-x64-cpu-20260720/libwhisper.so.0`, modelFilePath: model, enableGPU: true, enableFlashAttention: false, gpuDeviceIndex: 0, alignmentHeadsPreset: WhisperAlignmentHeadsPreset.WHISPER_AHEADS_N_TOP_MOST, alignmentHeadsTopCount: layers, logLevel: 3 });
const put = (name, x) => fs.writeFileSync(path.join(out, name), Buffer.from(x.buffer, x.byteOffset, x.byteLength));
let t = performance.now(); await c.encodeSamples(samples, 4); console.log('encode', (performance.now() - t).toFixed(0), 'ms');
const start = english ? [50257] : [50258, 50259, 50359], time = english ? 50363 : 50364;
for (const [name, tokens, at] of [['first', [start[0]], 0], ['start', start, 0], ['next', [time], start.length + 1]]) {
	t = performance.now(); await c.decodeTokens(tokens, at, 4); const l = c.getLogits(); put(`${id}.${name}`, l); const q = await c.getCrossAttentionQKs(); put(`${id}.${name}.att`, q.data);
	let best = 0; l.forEach((x, i) => { if (x > l[best]) best = i; }); console.log(name, l.length, 'best', best, l[best].toFixed(4), 'attention', q.dimensions.join('x'), (performance.now() - t).toFixed(0), 'ms');
}
