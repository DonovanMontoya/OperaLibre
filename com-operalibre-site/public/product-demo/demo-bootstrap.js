// Start the release frontend with a public-domain fixture in its built-in, on-device demo mode.
localStorage.setItem('operalibre.demoMode', 'true');

// The release preloads an optional import list even in demo mode. Keep all
// server requests inside this demonstration, without connecting a real account.
const nativeFetch = window.fetch.bind(window);
window.fetch = (input, init) => {
  const url = new URL(input instanceof Request ? input.url : input, window.location.href);
  if (url.pathname.includes('/api/')) {
    if (url.pathname.endsWith('/api/libation/books')) {
      return Promise.resolve(new Response('[]', { headers: { 'Content-Type': 'application/json' } }));
    }
    return Promise.resolve(new Response(JSON.stringify({ error: 'Server connections are unavailable in this website demo.' }), { status: 403, headers: { 'Content-Type': 'application/json' } }));
  }
  return nativeFetch(input, init);
};
