const menuButton = document.querySelector('.menu-toggle');
const nav = document.querySelector('#site-nav');

function closeMenu({ restoreFocus = false } = {}) {
  menuButton?.setAttribute('aria-expanded', 'false');
  nav?.classList.remove('is-open');
  if (restoreFocus) menuButton?.focus();
}

menuButton?.addEventListener('click', () => {
  const open = menuButton.getAttribute('aria-expanded') !== 'true';
  menuButton.setAttribute('aria-expanded', String(open));
  nav.classList.toggle('is-open', open);
});
nav?.addEventListener('click', (event) => {
  if (event.target.closest('a')) closeMenu();
});
document.addEventListener('keydown', (event) => {
  if (event.key === 'Escape' && menuButton?.getAttribute('aria-expanded') === 'true') closeMenu({ restoreFocus: true });
});
window.matchMedia('(min-width: 761px)').addEventListener('change', (event) => {
  if (event.matches) closeMenu();
});

const copyButton = document.querySelector('#copy-command');
const copyStatus = document.querySelector('#copy-status');
let copyTimer;
copyButton?.addEventListener('click', async () => {
  const text = document.querySelector('#install-code').textContent.trim();
  clearTimeout(copyTimer);
  try {
    await navigator.clipboard.writeText(text);
    copyButton.textContent = 'Copied';
    copyStatus.textContent = 'Install command copied. Paste it into Terminal when you’re ready.';
    copyTimer = setTimeout(() => { copyButton.textContent = 'Copy'; }, 2400);
  } catch {
    const selection = window.getSelection();
    const range = document.createRange();
    range.selectNodeContents(document.querySelector('#install-code'));
    selection.removeAllRanges();
    selection.addRange(range);
    copyStatus.textContent = 'The command is selected. Press ⌘C on Mac or Ctrl+C to copy.';
  }
});

const resetDemo = document.querySelector('#reset-demo');
resetDemo?.addEventListener('click', () => {
  const frame = document.querySelector('#demo-frame');
  resetDemo.disabled = true;
  // Unload the player before clearing progress: it saves its position on exit.
  frame.addEventListener('load', () => {
    const keys = Object.keys(localStorage).filter((key) => key.startsWith('operalibre.demoProgress') || key.includes('.operalibre-on-device-demo.'));
    for (const key of keys) localStorage.removeItem(key);
    frame.addEventListener('load', () => {
      resetDemo.disabled = false;
      document.querySelector('#demo-status').textContent = 'Demo progress reset. The library has reloaded.';
    }, { once: true });
    frame.src = '/product-demo/index.html';
  }, { once: true });
  frame.src = 'about:blank';
});
