import { createServer } from 'vite';
import { refuseUnmockedApi } from '../unmockedApi';

const ENV_KEY = 'OPERALIBRE_LIFECYCLE_VITE_URL';

// Start one Vite dev server for the browser lifecycle suite so parallel
// workers share its module graph and never race on node_modules/.vite.
export default async function globalSetup() {
  const projects = process.argv.flatMap((arg, index, argv) => {
    if (arg.startsWith('--project=')) return [arg.slice('--project='.length)];
    if (arg === '--project' && argv[index + 1]) return [argv[index + 1]];
    return [];
  });
  if (projects.length > 0 && !projects.includes('browser')) return;

  const server = await createServer({ plugins: [refuseUnmockedApi()], server: { host: '127.0.0.1', port: 0, watch: null } });
  await server.listen();
  process.env[ENV_KEY] = server.resolvedUrls!.local[0];
  return async () => {
    delete process.env[ENV_KEY];
    await server.close();
  };
}
