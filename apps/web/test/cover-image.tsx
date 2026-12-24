import { useState } from 'react';
import { flushSync } from 'react-dom';
import { createRoot } from 'react-dom/client';
import { CoverImage } from '../src/CoverArt';
import '../src/styles.css';

// Drives CoverImage directly so a spec can count onLoad calls and read the
// frame in the same task as the commit, before the browser paints.
declare global {
  interface Window {
    coverFixture: {
      loads: string[];
      mount: (source: string, preview?: string) => boolean;
      show: (source: string) => boolean;
      rerender: () => void;
    };
  }
}

const loads: string[] = [];
let setSource: (source: string) => void = () => undefined;
let bump: () => void = () => undefined;

function Fixture({ initial, preview }: { initial: string; preview?: string }) {
  const [source, set] = useState(initial);
  const [, setTick] = useState(0);
  setSource = set;
  bump = () => setTick(tick => tick + 1);
  return <div data-testid="cover">
    <CoverImage source={source} preview={preview} className="large-cover" small={false}
      onLoad={() => loads.push(source)} onError={() => loads.push(`error:${source}`)} />
  </div>;
}

const root = createRoot(document.getElementById('root')!);
const loadedNow = () => document.querySelector('.cover-art-frame')?.classList.contains('is-loaded') ?? false;

window.coverFixture = {
  loads,
  // True when the frame is already loaded at the end of the commit, before any paint.
  mount: (source, preview) => { flushSync(() => root.render(<Fixture initial={source} preview={preview} />)); return loadedNow(); },
  show: (source) => { flushSync(() => setSource(source)); return loadedNow(); },
  rerender: () => { flushSync(() => bump()); },
};
