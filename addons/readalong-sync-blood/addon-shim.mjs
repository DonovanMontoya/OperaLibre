// Ships as `recognize.mjs` in the add-on, so that servers that start `node recognize.mjs ...` need no change: this
// process becomes the Blood program at once, and Node is gone from memory.
import path from 'node:path';
import { fileURLToPath } from 'node:url';
const program = path.join(path.dirname(fileURLToPath(import.meta.url)), 'recognizer');
process.execve(program, [program, ...process.argv.slice(2)], process.env);
