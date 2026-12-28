import { createRoot } from 'react-dom/client';
import Wrapped from '../src/Wrapped';
import { demoWrapped } from '../src/wrappedModel';
import type { AuthUser } from '../src/types';
import { library } from './performance/fixtures';
import '../src/styles.css';

localStorage.setItem('operalibre.serverUrl', location.origin);
const books = library(8).map(book => ({ ...book, coverArtUrl: `/api/books/${book.id}/cover?v=original`, coverArtContentType: 'image/png' }));
const demo = demoWrapped(books, 2026);
const summary = { ...demo, finished: books.map((book, index) => ({ bookId: book.id, title: book.title,
  coverArtUrl: book.coverArtUrl, finishedOn: `2026-0${index + 1}-14` })) };
const user: AuthUser = { id: 'reader', username: 'reader', isAdmin: false, isOwner: false,
  canApproveLibationRequests: false, allowedBookIds: null, libationAccess: 'approval' };
createRoot(document.getElementById('root')!).render(
  <Wrapped user={user} books={books} onClose={() => undefined} initialSummary={summary} />);
