import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testMatch: "a11y.spec.mjs",
  use: { baseURL: "http://127.0.0.1:4317/dbboard/" },
  webServer: { command: "node serve.mjs", url: "http://127.0.0.1:4317/dbboard/", reuseExistingServer: false },
  projects: [
    { name: "desktop", use: { ...devices["Desktop Chrome"] } },
    { name: "phone", use: { ...devices["Desktop Chrome"], viewport: { width: 320, height: 640 } } },
  ],
});
