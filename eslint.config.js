import js from '@eslint/js';
import ts from 'typescript-eslint';
import hooks from 'eslint-plugin-react-hooks';
export default ts.config(
  {
    ignores: [
      '**/dist/**',
      '**/target/**',
      '**/gen/**',
      '**/.wrangler/**',
      'node_modules/**',
      // The Fumadocs wiki is self-contained: it has its own dependencies, lint config and CI job.
      'apps/wiki/**',
      // Injected into web pages by Bridge Native's browser driver (a single function expression).
      'native/src/browser.js',
    ],
  },
  js.configs.recommended,
  ...ts.configs.recommended,
  {
    files: ['**/*.{ts,tsx}'],
    plugins: { 'react-hooks': hooks },
    rules: {
      ...hooks.configs.recommended.rules,
      '@typescript-eslint/no-explicit-any': 'error',
      'react-hooks/set-state-in-effect': 'off',
      'react-hooks/refs': 'off',
      // React Compiler is not enabled; TanStack Virtual is intentionally managed at runtime.
      'react-hooks/incompatible-library': 'off',
    },
  },
  { files: ['**/*.js'], languageOptions: { globals: { process: 'readonly' } } },
);
