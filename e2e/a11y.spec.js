import { test, expect } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';
import { ipcMock } from './ipc-mock.js';

const PAGES = ['index.html', 'widget.html', 'menu.html'];

for (const locale of ['en', 'ar']) {
  for (const page of PAGES) {
    test(`${page} (${locale}) has no WCAG A/AA violations`, async ({ page: tab }) => {
      await tab.addInitScript(ipcMock(locale));
      await tab.goto(`/${page}`);
      await tab.waitForLoadState('networkidle');
      const { violations } = await new AxeBuilder({ page: tab })
        .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
        .analyze();
      expect(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`)).toEqual([]);
    });
  }
}

for (const locale of ['en', 'ar']) {
  for (const section of ['voice', 'appearance', 'about']) {
    test(`panel page ${section} (${locale}) has no WCAG A/AA violations`, async ({ page }) => {
      await page.addInitScript(ipcMock(locale));
      await page.goto('/index.html');
      await page.waitForLoadState('networkidle');
      await page.click(`.dash-nav-btn[data-page="${section}"]`);
      await expect(page.locator(`#page-${section}`)).toBeVisible();
      const { violations } = await new AxeBuilder({ page })
        .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'])
        .analyze();
      expect(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`)).toEqual([]);
    });
  }
}

test('the panel sets lang and dir for Arabic', async ({ page }) => {
  await page.addInitScript(ipcMock('ar'));
  await page.goto('/index.html');
  await expect(page.locator('html')).toHaveAttribute('lang', 'ar');
  await expect(page.locator('html')).toHaveAttribute('dir', 'rtl');
});

// R-19: with forced colors the focus ring and the control borders stay visible.
test('controls keep a visible focus outline under forced colors', async ({ page }) => {
  await page.emulateMedia({ forcedColors: 'active' });
  await page.addInitScript(ipcMock('en'));
  await page.goto('/index.html');
  await page.waitForLoadState('networkidle');
  const button = page.locator('button:visible').first();
  await button.focus();
  const outline = await button.evaluate((el) => {
    const s = getComputedStyle(el);
    return { style: s.outlineStyle, width: parseFloat(s.outlineWidth) };
  });
  expect(outline.style).not.toBe('none');
  expect(outline.width).toBeGreaterThan(0);
});
