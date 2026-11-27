import { lazy, Suspense, memo, isValidElement, useRef, useState } from 'react';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
const HighlightedMarkdown = lazy(() => import('./HighlightedMarkdown'));
import { Check, Clipboard } from 'lucide-react';
const plugins = [remarkGfm];

function CodeBlock({ children }: { children: React.ReactNode }) {
  const ref = useRef<HTMLPreElement>(null);
  const [copied, setCopied] = useState(false);
  const code = isValidElement<{ className?: string }>(children) ? children : undefined;
  const lang = /language-([\w+#-]+)/.exec(code?.props.className ?? '')?.[1];
  return (
    <div className="code-block">
      <div className="code-head">
        <span>{lang ?? 'code'}</span>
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
      </div>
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
