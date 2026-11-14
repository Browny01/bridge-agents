import { memo } from 'react';
// A small inline-only renderer keeps sidebar rows cheap and never creates nested links.
export const SidebarPreview = memo(function SidebarPreview({ text }: { text: string }) {
  return (
    <>
      {text
        .split(/(\*\*[^*]+\*\*|__[^_]+__|`[^`]+`|\*[^*]+\*)/g)
        .map((part, i) =>
          /^(\*\*|__)/.test(part) ? (
            <strong key={i}>{part.slice(2, -2)}</strong>
          ) : part.startsWith('`') ? (
            <code key={i}>{part.slice(1, -1)}</code>
          ) : part.startsWith('*') && part.endsWith('*') ? (
            <em key={i}>{part.slice(1, -1)}</em>
          ) : (
            part
          ),
        )}
    </>
  );
});
