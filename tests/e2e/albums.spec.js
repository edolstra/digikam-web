// Creating sub-albums: the navbar's New sub-album button. Fixture
// (src/fixture.rs): /Collection/Animals has the sub-album Cats. Every test
// removes what it created, as the server is shared by the whole suite.
const fs = require('fs');
const path = require('path');
const { test, expect } = require('@playwright/test');

const ALBUM = '/photos/Collection/Animals';
const OPEN = /(^|\s)open(\s|$)/;

const SHOT_DIR =
  process.env.E2E_SCREENSHOT_DIR || path.join(__dirname, 'test-results', 'screenshots');
fs.mkdirSync(SHOT_DIR, { recursive: true });
function shot(page, name) {
  return page.screenshot({ path: path.join(SHOT_DIR, name + '.png') });
}

async function albumPaths(request) {
  const r = await request.get('/api/albums');
  expect(r.ok()).toBeTruthy();
  return (await r.json()).map((a) => a.path);
}

test('the navbar button creates a sub-album and opens it; u removes it again', async ({ page, request }) => {
  await page.goto(ALBUM);
  await expect(page.locator('#item-Cats')).toBeVisible();
  const add = page.locator('.navbar .newalbum-btn');
  await expect(add).toBeVisible();

  await add.click();
  const dlg = page.locator('#confirm');
  await expect(dlg.locator('.confirm-text')).toHaveText('New album in /Collection/Animals');
  await expect(dlg.locator('.confirm-input')).toBeFocused();
  await expect(dlg.locator('.confirm-ok')).toBeDisabled();
  // Typing reaches the text box: none of the page's key bindings (`g`, `u`,
  // `x`, the arrows) fire meanwhile.
  await page.keyboard.type('Birds gux');
  await page.keyboard.press('ArrowLeft');
  for (let i = 0; i < 3; i++) await page.keyboard.press('Backspace');
  await page.keyboard.press('End');
  await page.keyboard.press('Backspace');
  await expect(dlg.locator('.confirm-input')).toHaveValue('Birds');
  await expect(page.locator('#picker')).not.toHaveClass(OPEN);
  await shot(page, 'album-new-dialog');
  await page.keyboard.press('Enter');

  // It opens the new (empty) album.
  await expect(page).toHaveURL(/\/photos\/Collection\/Animals\/Birds$/);
  await expect(page.locator('#toast')).toHaveText('created album /Collection/Animals/Birds');
  await expect(page.locator('#photos')).toContainText('No photos or videos in this album.');
  // No sub-albums of its own; the button is still there for one.
  await expect(page.locator('#subalbums .albums')).toHaveCount(0);
  await expect(add).toBeVisible();
  expect(await albumPaths(request)).toContain('/Collection/Animals/Birds');
  await shot(page, 'album-new-created');

  // Go to album lists it, among the recently used too.
  await page.keyboard.press('g');
  const picker = page.locator('#picker');
  await expect(picker).toHaveClass(OPEN);
  await expect(picker.locator('.picker-list .picker-row[data-path="/Collection/Animals/Birds"]')).toBeVisible();
  await expect(picker.locator('.picker-mru .picker-row').last()).toHaveAttribute('data-path', '/Collection/Animals/Birds');
  await page.keyboard.press('Escape');

  // Undo: gone, and back in the parent.
  await page.keyboard.press('u');
  await expect(page.locator('#toast')).toHaveText('Undone: creation of album /Collection/Animals/Birds');
  await expect(page).toHaveURL(/\/photos\/Collection\/Animals$/);
  expect(await albumPaths(request)).not.toContain('/Collection/Animals/Birds');
});

test('an existing name is refused; Cancel creates nothing', async ({ page, request }) => {
  await page.goto(ALBUM);
  await expect(page.locator('#item-Cats')).toBeVisible();
  const add = page.locator('.navbar .newalbum-btn');
  const before = await albumPaths(request);

  await add.click();
  await page.locator('#confirm .confirm-input').fill('Cats');
  await page.locator('#confirm .confirm-ok').click();
  await expect(page.locator('#toast')).toContainText('already exists');
  await expect(page).toHaveURL(/\/photos\/Collection\/Animals$/);

  await add.click();
  await page.locator('#confirm .confirm-input').fill('Nope');
  await page.locator('#confirm .confirm-cancel').click();
  await expect(page.locator('#confirm')).toHaveCount(0);
  await expect(page).toHaveURL(/\/photos\/Collection\/Animals$/);
  expect(await albumPaths(request)).toEqual(before);
});

test('no New sub-album button at the top level (collections are not created here)', async ({ page }) => {
  await page.goto('/');
  await expect(page.locator('#subalbums .album').first()).toBeVisible();
  await expect(page.locator('.navbar .newalbum-btn')).toBeHidden();
  // It comes back on entering a collection.
  await page.locator('#subalbums .album').first().click();
  await expect(page).toHaveURL(/\/photos\/Collection$/);
  await expect(page.locator('.navbar .newalbum-btn')).toBeVisible();
});
