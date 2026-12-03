const preset = require('../../packages/ui-tokens/tailwind-preset.cjs');

/** @type {import('tailwindcss').Config} */
module.exports = {
  presets: [preset],
  content: ['./index.html', './crates/**/src/**/*.rs'],
};
