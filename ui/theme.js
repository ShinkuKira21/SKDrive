// Runs before the page is drawn, so the wrong theme never flashes up.
const wantsDark = matchMedia('(prefers-color-scheme: dark)');
window.theme = {
  get: () => localStorage.getItem('theme') || 'system',
  set: t => { localStorage.setItem('theme', t); window.theme.apply(); },
  apply: () => { const t = window.theme.get(); document.documentElement.dataset.theme = t === 'system' ? (wantsDark.matches ? 'dark' : 'light') : t; },
};
wantsDark.addEventListener('change', window.theme.apply);
window.theme.apply();
