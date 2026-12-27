// node ref_model.mjs MODEL_FOLDER SOUND.wav [THREADS]   runs the reference runtime on any model folder and prints what it heard
import { createRequire } from 'node:module';
const sherpa = createRequire('/srv/operalibre-app/addons/readalong-sync/recognize.mjs')('sherpa-onnx-node');
const [folder, sound, threads = '1'] = process.argv.slice(2);
const r = new sherpa.OfflineRecognizer({ featConfig: { sampleRate: 16000, featureDim: 80 }, modelConfig: { transducer: { encoder: `${folder}/encoder.int8.onnx`, decoder: `${folder}/decoder.int8.onnx`, joiner: `${folder}/joiner.int8.onnx` }, tokens: `${folder}/tokens.txt`, modelType: 'nemo_transducer', numThreads: Number(threads), provider: 'cpu', debug: 0 } });
const w = sherpa.readWave(sound), s = r.createStream(); s.acceptWaveform(w); r.decode(s); const x = r.getResult(s);
console.log(x.text, x.timestamps.length);
