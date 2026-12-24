import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import BookRatingRow from '../src/BookRatingRow';
import '../src/styles.css';

localStorage.setItem('operalibre.serverUrl', location.origin);

function Fixture() {
  const [bookId, setBookId] = useState('first');
  return <>
    <button onClick={() => setBookId('second')}>Next book</button>
    <BookRatingRow bookId={bookId} title={bookId} />
  </>;
}

createRoot(document.getElementById('root')!).render(<Fixture />);
