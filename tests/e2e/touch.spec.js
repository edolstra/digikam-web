// Touch taps in the lightbox (as on a phone): hasTouch makes Playwright's tap()
// send real touch events, which the browser follows with a synthetic click —
// the sequence that once closed a modal right after a tap opened it.
// Fixture (src/fixture.rs): /Collection/Animals has images 100 and 107.
const { test, expect } = require('@playwright/test');

const ALBUM = '/photos/Collection/Animals?video=false';
const OPEN = /(^|\s)open(\s|$)/;

test.use({ hasTouch: true });

async function openLightbox(page) {
  await page.goto(ALBUM);
  await page.locator('#item-100').tap();
  const lb = page.locator('#lightbox');
  await expect(lb).toHaveClass(OPEN);
  // Settled: fullscreen, and the image loaded.
  await expect
    .poll(() => page.evaluate(() => document.fullscreenElement && document.fullscreenElement.id))
    .toBe('lightbox');
  const img = page.locator('#lb-img');
  await expect.poll(() => img.evaluate((el) => el.naturalWidth)).toBeGreaterThan(0);
  // The controls show on a tap on the media (if they're hidden by then).
  if (/(^|\s)idle(\s|$)/.test(await lb.getAttribute('class'))) await img.tap();
  await expect(lb).not.toHaveClass(/(^|\s)idle(\s|$)/);
}

for (const act of ['tags', 'move']) {
  test(`tapping ${act} in the lightbox opens the picker, and it stays open`, async ({ page }) => {
    await openLightbox(page);
    await page.locator(`.lb-act[data-act="${act}"]`).tap();
    const picker = page.locator('#picker');
    await expect(picker).toHaveClass(OPEN);
    // Still open once the tap's synthetic click has come and gone.
    await page.waitForTimeout(500);
    await expect(picker).toHaveClass(OPEN);
    // Opened by a tap, the filter box isn't focused (no on-screen keyboard
    // popping up); typing on a hardware keyboard still goes into it.
    const filter = page.locator('#picker-filter');
    await expect(filter).not.toBeFocused();
    await expect(picker.locator('.picker-box')).toBeFocused();
    await page.keyboard.type('xy');
    await expect(filter).toBeFocused();
    await expect(filter).toHaveValue('xy');
    // A tap on the backdrop still dismisses it.
    await page.touchscreen.tap(5, 5);
    await expect(picker).not.toHaveClass(OPEN);
    await expect(page.locator('#lightbox')).toHaveClass(OPEN);
  });
}

for (const act of ['trash', 'yandex']) {
  test(`tapping ${act} in the lightbox shows the confirmation, and it stays`, async ({ page, request }) => {
    await openLightbox(page);
    await page.locator(`.lb-act[data-act="${act}"]`).tap();
    const dlg = page.locator('#confirm');
    await expect(dlg).toBeVisible();
    await page.waitForTimeout(500);
    await expect(dlg).toBeVisible();
    await dlg.locator('.confirm-cancel').tap();
    await expect(dlg).toHaveCount(0);
    expect((await request.get('/api/photos/100')).status()).toBe(200);
  });
}
