// axe on both pages, at desktop width and at 320 px (docs/a11y/).
//
//   cd site && pnpm install && pnpm exec playwright install chromium && pnpm run test:a11y
//
// The bar is WCAG 2.2 AA: a critical or serious violation fails the run.
// Moderate and minor ones are printed, not failed: the one that remains is
// the skip link standing outside every landmark, which is where a skip link
// belongs.
import { test, expect } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";

for (const path of ["", "ja/"]) {
  test(`axe finds nothing critical or serious on /${path}`, async ({ page }) => {
    // Analytics is not part of the page under test, and CI has no business
    // sending a visit to it.
    await page.route(/google(tagmanager|-analytics)\.com/, (route) => route.abort());
    // The release list is fetched live; a canned empty reply keeps the
    // check from depending on GitHub's rate limit.
    await page.route("https://api.github.com/**", (route) => route.fulfill({ status: 404, body: "{}" }));
    await page.goto(path);
    const result = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
      .analyze();
    const blocking = result.violations.filter((v) => v.impact === "critical" || v.impact === "serious");
    for (const v of result.violations) {
      console.log(`${v.impact} ${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`);
    }
    expect(blocking.map((v) => v.id)).toEqual([]);
  });

  test(`the first Tab on /${path} reaches the skip link, and it lands on main`, async ({ page }) => {
    await page.route(/google(tagmanager|-analytics)\.com/, (route) => route.abort());
    await page.goto(path);
    await page.keyboard.press("Tab");
    await expect(page.locator("a.skip")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(/#main$/);
  });

  test(`/${path} does not scroll sideways`, async ({ page }) => {
    await page.route(/google(tagmanager|-analytics)\.com/, (route) => route.abort());
    await page.goto(path);
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    expect(overflow).toBeLessThanOrEqual(0);
  });
}
