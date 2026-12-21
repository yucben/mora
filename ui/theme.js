// Run before the stylesheet and the app module, including in the desktop WebView.
(() => {
  const root = document.documentElement;
  const system = window.matchMedia('(prefers-color-scheme: dark)');
  const key = 'mora.theme';
  let mode = 'system';
  try {
    const saved = localStorage.getItem(key);
    if (saved === 'light' || saved === 'dark') mode = saved;
  } catch {
    // Restricted profiles can still change the theme for this session.
  }

  function apply() {
    const theme = mode === 'system' ? (system.matches ? 'dark' : 'light') : mode;
    if (root.dataset.theme === theme && root.dataset.themeMode === mode) return;
    root.dataset.themeMode = mode;
    root.dataset.theme = theme;
    window.dispatchEvent(new Event('themechange'));
  }

  window.moraTheme = {
    get mode() { return mode; },
    set(next) {
      mode = next;
      apply();
      try {
        localStorage.setItem(key, mode);
      } catch {
        // Keep the in-memory selection.
      }
    },
  };
  apply();
  system.addEventListener('change', apply);
})();
