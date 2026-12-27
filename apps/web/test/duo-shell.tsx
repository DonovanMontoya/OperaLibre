// Production shell with browser-only native-platform detection. Tests supply
// synthetic API responses; no device bridge or personal server is contacted.
import { Capacitor } from '@capacitor/core';
import { createRoot } from 'react-dom/client';
import App from '../src/App';
import { markNativePlatform } from '../src/native';
import '../src/styles.css';

Capacitor.isNativePlatform = () => true;
Capacitor.getPlatform = () => new URLSearchParams(location.search).get('platform') === 'android' ? 'android' : 'ios';
Capacitor.isPluginAvailable = name => name === 'LibroDevice' && new URLSearchParams(location.search).has('libro');
// A spec that seeds its own server connection keeps it.
if (!localStorage.getItem('operalibre.serverUrl')) {
  localStorage.setItem('operalibre.serverUrl', location.origin);
}
markNativePlatform();
createRoot(document.getElementById('root')!).render(<App />);
