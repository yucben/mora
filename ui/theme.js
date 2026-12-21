// Run before the stylesheet and the app module, including in the desktop WebView.
(() => {
  const root = document.documentElement;
  const system = window.matchMedia('(prefers-color-scheme: dark)');
  const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)');
  const key = 'mora.theme';
  let mode = 'system';
  let revealing = false;
  try {
    const saved = localStorage.getItem(key);
    if (saved === 'light' || saved === 'dark') mode = saved;
  } catch {
    // Restricted profiles can still change the theme for this session.
  }

  function paint() {
    const theme = window.moraTheme.resolved;
    if (root.dataset.theme === theme && root.dataset.themeMode === mode) return;
    root.dataset.themeMode = mode;
    root.dataset.theme = theme;
    window.dispatchEvent(new Event('themechange'));
  }

  function apply() {
    if (revealing) return;
    const button = document.getElementById('theme');
    if (!button || !document.startViewTransition || reducedMotion.matches ||
        root.dataset.theme === window.moraTheme.resolved) return paint();

    const box = button.getBoundingClientRect();
    const x = box.left + box.width / 2;
    const y = box.top + box.height / 2;
    const reach = Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y));
    revealing = true;
    const reveal = document.startViewTransition(() => {
      if (root.dataset.theme === window.moraTheme.resolved) reveal.skipTransition();
      // Capture only the old page so clicks still reach the live controls.
      root.style.viewTransitionName = 'none';
      root.style.setProperty('--theme-center', `${x}px ${y}px`);
      root.style.setProperty('--theme-reach', `${reach}px`);
      paint();
    });
    reveal.ready.catch(() => {}); // A second click can skip the capture.
    reveal.finished.then(() => {
      root.style.viewTransitionName = '';
      revealing = false;
      apply(); // Honor the latest selection without cutting the reveal short.
    });
  }

  window.moraTheme = {
    get mode() { return mode; },
    get resolved() { return mode === 'system' ? (system.matches ? 'dark' : 'light') : mode; },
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
  paint();
  system.addEventListener('change', apply);
})();
