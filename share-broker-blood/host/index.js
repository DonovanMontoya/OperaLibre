// The Worker. Cloudflare compiles the program when the Worker is put there, and hands it over as a module.
import program from "./broker.wasm";
import { broker } from "./broker.js";
const { default: front, SecureRoom } = broker(program);
export { SecureRoom };
export default front;
