// Browser fixture for Administration's list of which books have chapter notes; no server.
import { createRoot } from 'react-dom/client';
import type { ChapterNotesBook } from '../src/api';
import { Experiments } from '../src/Experiments';
import '../src/styles.css';

const options = new URLSearchParams(location.search);
localStorage.setItem('operalibre.serverUrl', location.origin);
if (options.has('dark')) document.documentElement.classList.add('native-app', 'platform-ios', 'dark-mode');

function book(title: string, author: string, total: number, missing: [number, number][], more: Partial<ChapterNotesBook> = {}): ChapterNotesBook {
  const written = total - missing.reduce((sum, [first, last]) => sum + last - first + 1, 0);
  return { id: title, title, author, total, written, saved: written, missing, canMake: true, generation: null, ...more };
}

let books = [
  book('Middlemarch', 'George Eliot', 86, [[12, 12], [40, 44]]),
  book('Bleak House', 'Charles Dickens', 67, [[30, 66]], { generation: { state: 'failed', step: '', completed: 30, total: 67, error: 'The model provider is rate limiting this key. Try again later.' } }),
  book('Piranesi', 'Susanna Clarke', 7, [[6, 6]], { canMake: false }),
  book('Stoner', 'John Williams', 17, [[9, 16]], { generation: { state: 'running', step: 'Writing notes for Chapter 10 of 17: Chapter Ten', completed: 9, total: 17 } }),
  book('The Wind in the Willows', 'Kenneth Grahame', 12, [[0, 11]]),
  book('Jonathan Strange & Mr Norrell', 'Susanna Clarke', 69, [[0, 68]]),
  book('The Left Hand of Darkness', 'Ursula K. Le Guin', 20, [[0, 19]], { saved: 20 }),
  book('Gilead', 'Marilynne Robinson', 1, []),
  book('A Room of One’s Own', 'Virginia Woolf', 6, []),
  book('The Secret History', 'Donna Tartt', 10, []),
  book('The Sound and the Fury', 'William Faulkner', 4, [[0, 3]], { canMake: false })
];

const fetch = window.fetch;
window.fetch = async (url, init) => {
  const path = new URL(String(url), location.href).pathname;
  if (!path.startsWith('/api/')) return fetch(url, init);
  if (path.endsWith('/chapter-notes/books')) {
    return options.has('old') ? Response.json({ message: 'Not found' }, { status: 404 }) : Response.json({ books });
  }
  const made = path.match(/^\/api\/books\/(.+)\/chapter-notes\/missing$/);
  if (made) {
    const id = decodeURIComponent(made[1]);
    books = books.map(entry => entry.id === id
      ? { ...entry, generation: { state: 'running', step: 'Waiting for other books to finish', completed: 0, total: entry.total } } : entry);
    return Response.json({ bookId: id, chapters: [], updatedAt: null, generation: null });
  }
  if (path.endsWith('/chapter-notes/provider')) {
    const { apiKey, ...provider } = JSON.parse(String(init?.body));
    Object.assign(window, { savedProvider: { ...provider, apiKey } });
    return Response.json({ enabled: true, canGenerate: true, transcriptionAvailable: false, provider: { ...provider, hasApiKey: !!apiKey } });
  }
  if (path.endsWith('/chapter-notes/schedule')) {
    return Response.json({ enabled: false, localTime: '02:00', timeZone: 'UTC', booksPerRun: 2, nextRunAt: null, lastQueued: null, lastError: null });
  }
  if (path.endsWith('/chapter-notes')) {
    return Response.json({
      enabled: true, canGenerate: true, transcriptionAvailable: false,
      provider: options.has('nomodel') ? null : { kind: 'anthropic', model: 'claude-opus-5-5', baseUrl: null, hasApiKey: true }
    });
  }
  return Response.json({ message: 'Not in this fixture' }, { status: 503 });
};

const noop = () => undefined;
createRoot(document.getElementById('root')!).render(
  <div className="admin-shell"><Experiments
    isOwner books={[]} listSlot={null} onOpenBook={id => { document.title = `Opened ${id}`; }}
    follow={{ status: null, checking: false, busy: null, onCheck: noop, onInstall: noop, onToggle: noop, onRemove: noop }}
  /></div>
);
