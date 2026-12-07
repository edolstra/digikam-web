// Moving items to the trash (always confirmed) and undoing it. Fixture
// (src/fixture.rs): album /Collection/Animals holds the sub-album Cats, images
// 100 (img001.jpg) and 107 (tagged.jpg) and video 102; grid order (newest
// first) is [100, 102, 107], each on its own day. Every test restores what it
// trashed, as the server is shared by the whole suite.
const fs = require('fs');
const path = require('path');
const { test, expect } = require('@playwright/test');

const ALBUM = '/photos/Collection/Animals';
const OPEN = /(^|\s)open(\s|$)/;
const SELECT_MODE = /(^|\s)select-mode(\s|$)/;
const TRASHED = /(^|\s)trashed(\s|$)/;
const SELECTED = /(^|\s)selected(\s|$)/;

const SHOT_DIR =
  process.env.E2E_SCREENSHOT_DIR || path.join(__dirname, 'test-results', 'screenshots');
fs.mkdirSync(SHOT_DIR, { recursive: true });
function shot(page, name) {
  return page.screenshot({ path: path.join(SHOT_DIR, name + '.png') });
}

async function longPress(page, selector) {
  const box = await page.locator(selector).boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.waitForTimeout(700);
  await page.mouse.up();
}

// Answer the next confirm() (accept or dismiss), recording its message.
function answerDialog(page, accept) {
  const seen = { message: null };
  page.once('dialog', async (d) => {
    seen.message = d.message();
    if (accept) await d.accept(); else await d.dismiss();
  });
  return seen;
}

async function status(request, id) {
  return (await request.get(`/api/photos/${id}`)).status();
}

test('Delete in the lightbox trashes the item, shows the next one; u restores it', async ({ page, request }) => {
  await page.goto(ALBUM + '?video=false');
  const count = page.locator('#photos > .count');
  await expect(count).toHaveText('2 photo(s) or video(s)');
  await page.locator('#item-100').click();
  const lb = page.locator('#lightbox');
  const img = page.locator('#lb-img');
  await expect(lb).toHaveClass(OPEN);
  await expect
    .poll(() => page.evaluate(() => document.fullscreenElement && document.fullscreenElement.id))
    .toBe('lightbox');

  const dialog = answerDialog(page, true);
  await page.keyboard.press('Delete');
  await expect(page.locator('#toast')).toHaveText('moved img001.jpg to the trash');
  expect(dialog.message).toBe('Move "img001.jpg" to the trash?');
  // The confirm dialog didn't cost the lightbox: it's on the next item.
  await expect(lb).toHaveClass(OPEN);
  await expect(img).toHaveAttribute('src', /\/api\/photos\/107\/file$/);
  await expect(page.locator('#lightbox .prev')).toBeDisabled();
  await shot(page, 'trash-lightbox-next');
  expect(await status(request, 100)).toBe(404);
  await expect(page.locator('#item-100')).toHaveClass(TRASHED);
  await expect(count).toHaveText('1 photo(s) or video(s)');

  // Undo, with the lightbox still open: back in the grid (and in the
  // lightbox's items: ← reaches it again).
  await page.keyboard.press('u');
  await expect(page.locator('#toast')).toHaveText('Undone: deletion of img001.jpg');
  expect(await status(request, 100)).toBe(200);
  await expect(page.locator('#item-100')).not.toHaveClass(TRASHED);
  await expect(count).toHaveText('2 photo(s) or video(s)');
  await page.keyboard.press('ArrowLeft');
  await expect(img).toHaveAttribute('src', /\/api\/photos\/100\/file$/);
});

test('the lightbox 🗑 button asks first; declining changes nothing', async ({ page, request }) => {
  await page.goto(ALBUM);
  await page.locator('#item-100').click();
  await page.mouse.move(10, 10); // reveal the controls
  const dialog = answerDialog(page, false);
  await page.locator('#lightbox .lb-act-trash').click();
  await expect.poll(() => dialog.message).toBe('Move "img001.jpg" to the trash?');
  await expect(page.locator('#lightbox')).toHaveClass(OPEN);
  await expect(page.locator('#lb-img')).toHaveAttribute('src', /\/api\/photos\/100\/file$/);
  expect(await status(request, 100)).toBe(200);
  await expect(page.locator('#item-100')).not.toHaveClass(TRASHED);
});

test('Delete in the grid trashes the keyboard-selected item', async ({ page, request }) => {
  await page.goto(ALBUM);
  // Home selects the first item (the Cats sub-album), → the first photo.
  await page.keyboard.press('Home');
  await page.keyboard.press('ArrowRight');
  await expect(page.locator('#item-100')).toHaveClass(SELECTED);

  answerDialog(page, true);
  await page.keyboard.press('Delete');
  await expect(page.locator('#toast')).toHaveText('moved img001.jpg to the trash');
  await expect(page.locator('#item-100')).toHaveClass(TRASHED);
  // Its day (heading + row) is gone with it; the selection moved on.
  await expect(page.locator('#photos h2:visible')).toHaveCount(2);
  await expect(page.locator('#item-102')).toHaveClass(SELECTED);
  await shot(page, 'trash-grid');

  // Delete on a sub-album does nothing.
  await page.keyboard.press('Home');
  await page.keyboard.press('Delete');
  await expect(page.locator('#photos h2:visible')).toHaveCount(2);

  await page.keyboard.press('u');
  await expect(page.locator('#toast')).toHaveText('Undone: deletion of img001.jpg');
  await expect(page.locator('#photos h2:visible')).toHaveCount(3);
  expect(await status(request, 100)).toBe(200);
});

test('trashing several items in selection mode, and undoing it', async ({ page, request }) => {
  await page.goto(ALBUM + '?video=false');
  await longPress(page, '#item-100');
  await page.locator('#item-107 .check').click();
  await expect(page.locator('.sel-count')).toHaveText('2 selected');

  const dialog = answerDialog(page, true);
  await page.locator('.sel-trash').click();
  await expect(page.locator('#toast')).toHaveText('moved 2 items to the trash');
  expect(dialog.message).toBe('Move 2 items to the trash?');
  await expect(page.locator('#item-100')).toHaveClass(TRASHED);
  await expect(page.locator('#item-107')).toHaveClass(TRASHED);
  // Still in selection mode, with nothing checked; the grid is empty.
  await expect(page.locator('body')).toHaveClass(SELECT_MODE);
  await expect(page.locator('.sel-count')).toHaveText('0 selected');
  await expect(page.locator('.sel-trash')).toBeDisabled();
  await expect(page.locator('#photos > .count')).toHaveText('0 photo(s) or video(s)');
  await shot(page, 'trash-selection');
  expect(await status(request, 100)).toBe(404);
  expect(await status(request, 107)).toBe(404);

  await page.keyboard.press('u');
  await expect(page.locator('#toast')).toHaveText('Undone: deletion of 2 items');
  await expect(page.locator('#item-100')).not.toHaveClass(TRASHED);
  await expect(page.locator('#item-107')).not.toHaveClass(TRASHED);
  await expect(page.locator('#photos > .count')).toHaveText('2 photo(s) or video(s)');
  expect(await status(request, 100)).toBe(200);
  expect(await status(request, 107)).toBe(200);
});
