import { lazy, Suspense, memo, useRef, useState } from 'react';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
const HighlightedMarkdown = lazy(() => import('./HighlightedMarkdown'));
import { Check, Clipboard } from 'lucide-react';
const plugins = [remarkGfm];

function CodeBlock({ children }: { children: React.ReactNode }) {
  const ref = useRef<HTMLPreElement>(null);
  const [copied, setCopied] = useState(false);
  return (
    <div className="code-block">
      <button
        onClick={() =>
          void navigator.clipboard
            .writeText(ref.current?.innerText ?? '')
            .then(() => setCopied(true))
            .catch(() => setCopied(false))
        }
      >
        {copied ? <Check size={14} /> : <Clipboard size={14} />} {copied ? 'Copied' : 'Copy code'}
      </button>
      <pre ref={ref}>{children}</pre>
    </div>
  );
}
export default memo(function Markdown({ text }: { text: string }) {
  const Renderer = text.includes('```') ? HighlightedMarkdown : ReactMarkdown;
  return (
    <Suspense fallback={<p>{text}</p>}>
      <Renderer
        remarkPlugins={plugins}
        components={{
          a: ({ href, children }) => (
            <a href={href} target="_blank" rel="noreferrer noopener">
              {children}
            </a>
          ),
          pre: ({ children }) => <CodeBlock>{children}</CodeBlock>,
          img: ({ src }) => (
            <span className="muted">
              {src?.startsWith('/')
                ? 'Image available below.'
                : '[Remote image omitted for privacy]'}
            </span>
          ),
        }}
      >
        {text}
      </Renderer>
    </Suspense>
  );
});
