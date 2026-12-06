import { defineConfig, devices } from "@playwright/test";

/**
 * End-to-end tests of the web build in a browser (docs/testing.md): scripts/e2eServer.ts
 * builds fake.html into e2e/.dist and serves it statically, where src/lib/platform/fake
 * stands in for the native shell, so no Rust, add-on, account or network is involved.
 *
 * POLAR_E2E_CHROMIUM=<path> runs the Chromium projects with that browser
 * instead of Playwright's own download (and leaves WebKit out), for machines
 * where `playwright install` can't fetch browsers.
 */
const chromium = process.env.POLAR_E2E_CHROMIUM;
const PORT = Number(process.env.PORT ?? 5199);
const launchOptions = chromium ? { executablePath: chromium, args: ["--no-sandbox", "--disable-gpu", "--no-proxy-server"] } : {};

export default defineConfig({
  testDir: "e2e",
  outputDir: "e2e/.results",
  timeout: 60_000,
  expect: { timeout: 10_000 },
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  workers: process.env.CI ? 4 : undefined,
  reporter: process.env.CI ? [["list"], ["html", { open: "never", outputFolder: "e2e/.report" }]] : "list",
  use: {
    baseURL: `http://127.0.0.1:${PORT}`,
    trace: "on-first-retry",
    screenshot: "only-on-failure",
    launchOptions,
  },
  webServer: {
    command: `bun scripts/e2eServer.ts --port ${PORT}`,
    url: `http://127.0.0.1:${PORT}/fake.html`,
    reuseExistingServer: !process.env.CI,
    timeout: 60_000,
  },
  projects: [
    { name: "desktop", testIgnore: /(tv|phone|performance)\.spec/, use: { ...devices["Desktop Chrome"], viewport: { width: 1440, height: 900 } } },
    { name: "phone", testMatch: /phone\.spec/, use: { ...devices["Pixel 7"] } },
    { name: "tv", testMatch: /tv\.spec/, use: { ...devices["Desktop Chrome"], viewport: { width: 1920, height: 1080 } } },
    // The timing tests (Chromium only: they read its trace). CI runs them in a job of their own with one
    // worker, so nothing else shares the CPU while they measure (#481).
    { name: "timing", testMatch: /performance\.spec/, use: { ...devices["Desktop Chrome"], viewport: { width: 1440, height: 900 }, trace: "off" } },
    ...(chromium
      ? []
      : [{ name: "desktop-webkit", testIgnore: /(tv|phone|performance)\.spec/, use: { ...devices["Desktop Safari"], viewport: { width: 1440, height: 900 } } }]),
  ],
});
