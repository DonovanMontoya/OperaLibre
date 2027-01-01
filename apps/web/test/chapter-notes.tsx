import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { ChapterNotesSchedulePanel } from '../src/ChapterNotesExperiment';
import { ChapterNotesPanel } from '../src/ChapterNotesPanel';
import { library } from './performance/fixtures';
import '../src/styles.css';

localStorage.setItem('operalibre.serverUrl', location.origin);
const books = library(2);

function Fixture() {
  const [book, setBook] = useState(books[0]);
  return <>
    <button onClick={() => setBook(books[1])}>Next book</button>
    <ChapterNotesPanel book={book} />
  </>;
}

createRoot(document.getElementById('root')!).render(
  location.search === '?schedule' ? <ChapterNotesSchedulePanel hasModel /> : <Fixture />
);
