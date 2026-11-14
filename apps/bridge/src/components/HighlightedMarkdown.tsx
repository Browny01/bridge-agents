import ReactMarkdown from 'react-markdown';
import rehypeHighlight from 'rehype-highlight';
import type { ComponentProps } from 'react';
const plugins = [rehypeHighlight];
export default function HighlightedMarkdown(props: ComponentProps<typeof ReactMarkdown>) {
  return <ReactMarkdown {...props} rehypePlugins={plugins} />;
}
