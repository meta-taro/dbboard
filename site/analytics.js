// Google Analytics 4 for the download page (ADR-0195).
//
// The gtag snippet Google hands out is an inline <script>, and the page's
// CSP refuses inline scripts on purpose (ADR-0047). So the bootstrap lives
// here, same-origin, and `script-src` names only the one Google host the
// library itself is fetched from.
//
// What it records is the visit and where it came from. The page itself has
// no forms, and nothing below sends anything of the visitor's own.
const MEASUREMENT_ID = 'G-NQTG8SG4W4';

window.dataLayer = window.dataLayer || [];
function gtag() {
  // gtag.js reads the `arguments` object, not an array, from the queue.
  window.dataLayer.push(arguments);
}
gtag('js', new Date());
gtag('config', MEASUREMENT_ID);
