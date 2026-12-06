// Runs before the first paint so the iPhone and iPad apps open in the saved
// appearance instead of painting light and switching once the bundle loads.
// main.tsx applies the same classes again (see markNativePlatform and
// applyStoredAppearance in src/appearance.ts); this only has to be early.
// A plain file rather than an inline script: the server's CSP allows no inline
// scripts, and Capacitor's bridge is already present at document start.
(function () {
  var capacitor = window.Capacitor;
  if (!capacitor || typeof capacitor.getPlatform !== "function" || capacitor.getPlatform() !== "ios") return;
  var root = document.documentElement;
  var read = function (key) {
    try {
      return window.localStorage.getItem(key);
    } catch (error) {
      return null;
    }
  };
  var mode = read("operalibre.iosDarkMode");
  var dark = mode === "dark" || mode === "true"
    || (mode !== "light" && mode !== "false" && !!window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches);
  var darkTheme = read("operalibre.darkTheme");
  var lightTheme = read("operalibre.lightTheme");
  root.classList.add("native-app", "platform-ios");
  if (dark) root.classList.add("dark-mode");
  if (darkTheme && darkTheme !== "warm" && /^[a-z-]+$/.test(darkTheme)) root.setAttribute("data-dark-theme", darkTheme);
  if (lightTheme && lightTheme !== "parchment" && /^[a-z-]+$/.test(lightTheme)) root.setAttribute("data-light-theme", lightTheme);
})();
