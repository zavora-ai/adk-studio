import { defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';

export default defineConfig({
  plugins: [react()],
  // Relative assets let the identical canonical bundle run at `/studio/` after
  // cutover and at `/studio-next/` during the reversible compatibility window.
  base: './',
  server: {
    proxy: {
      '/studio-next/api': 'http://127.0.0.1:8788',
      '/api/v1/studio': 'http://127.0.0.1:8788',
    },
  },
  test: {
    environment: 'jsdom',
    globals: true,
  },
});
