export type DocsTheme = 'light' | 'dark';

/** Where the choice is kept; read before the first paint (`THEME_SCRIPT`). */
export const THEME_KEY = 'oxide-docs-theme';

/** Runs in `<head>`: the chosen theme on `<html>` before anything is drawn. */
export const THEME_SCRIPT = `try{var t=localStorage.getItem('${THEME_KEY}');if(t==='dark'||t==='light')document.documentElement.dataset.docsTheme=t}catch(e){}`;
