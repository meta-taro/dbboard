// Google Analytics 4 for the download page (ADR-0195).
//
// The gtag snippet Google hands out is an inline <script>, and the page's
// CSP refuses inline scripts on purpose (ADR-0047). So the bootstrap lives
// here, same-origin, and `script-src` names only the one Google host the
// library itself is fetched from.
//
// gtag.js is ~190 KB. Fetched from <head> it competed with the page itself
// and took the mobile Lighthouse score from 99 to 78, so this file is
// deferred and asks for the library only once the page has loaded: the
// visit is still counted, after the visitor already sees the page.
//
// What it records is the visit and where it came from. The page itself has
// no forms, and nothing below sends anything of the visitor's own.
const MEASUREMENT_ID = 'G-NQTG8SG4W4';
const LIBRARY = `https://www.googletagmanager.com/gtag/js?id=${MEASUREMENT_ID}`;

window.dataLayer = window.dataLayer || [];
function gtag() {
  // gtag.js reads the `arguments` object, not an array, from the queue.
  window.dataLayer.push(arguments);
}
gtag('js', new Date());
gtag('config', MEASUREMENT_ID);

function loadLibrary() {
  const script = document.createElement('script');
  script.async = true;
  script.src = LIBRARY;
  document.head.appendChild(script);
}

if (document.readyState === 'complete') loadLibrary();
else window.addEventListener('load', loadLibrary, { once: true });
