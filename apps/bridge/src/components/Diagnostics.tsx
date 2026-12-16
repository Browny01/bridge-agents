import { useEffect, useRef, useState } from 'react';
import { Copy, Download, ShieldAlert } from 'lucide-react';
import { Badge, Button } from '@bridge/ui';
import { Group } from './settings-ui';
import { useBridge } from '../lib/store';

const levels = {
  all: () => true,
  warn: (line: string) => /\b(warn(ing)?|error|err|fatal|critical|exception)\b/i.test(line),
  error: (line: string) => /\b(error|err|fatal|critical|exception)\b/i.test(line),
};
type Level = keyof typeof levels;
const tones = { connected: 'success', connecting: 'warning', error: 'danger' } as const;

/** Host log with a toolbar (level filter, copy, download), a privacy note and the connection pill. */
export function Diagnostics({ text }: { text: string }) {
  const status = useBridge((s) => s.status);
  const [level, setLevel] = useState<Level>('all');
  const [copied, setCopied] = useState(false);
  const log = useRef<HTMLPreElement>(null);
  const shown = text.split('\n').filter(levels[level]).join('\n') || 'No matching log entries.';
  // Keep the newest lines in view when the log or filter changes.
  useEffect(() => {
    log.current?.scrollTo({ top: log.current.scrollHeight });
  }, [shown]);
  const copy = () =>
    void navigator.clipboard.writeText(shown).then(() => {
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    });
  const download = () => {
    const url = URL.createObjectURL(new Blob([shown], { type: 'text/plain' }));
    const a = Object.assign(document.createElement('a'), {
      href: url,
      download: 'bridge-host.log',
    });
    a.click();
    URL.revokeObjectURL(url);
  };
  return (
    <>
      <Group
        title="Host log"
        description="Recent host diagnostics. Credentials are redacted before display."
      >
        <p className="security-note diagnostics-note">
          <ShieldAlert size={16} aria-hidden="true" />
          Host logs can include prompts and file paths. Review before sharing.
        </p>
        <div className="diagnostics-toolbar">
          <div className="segmented" role="group" aria-label="Log level">
            {(['all', 'warn', 'error'] as const).map((l) => (
              <button key={l} type="button" aria-pressed={level === l} onClick={() => setLevel(l)}>
                {{ all: 'All', warn: 'Warnings', error: 'Errors' }[l]}
              </button>
            ))}
          </div>
          <Button variant="ghost" onClick={copy}>
            <Copy size={14} aria-hidden="true" />
            {copied ? 'Copied' : 'Copy'}
          </Button>
          <Button variant="ghost" onClick={download}>
            <Download size={14} aria-hidden="true" />
            Download
          </Button>
        </div>
        <pre className="diagnostic-log" ref={log} tabIndex={0}>
          {shown}
        </pre>
      </Group>
      <Group title="Connection">
        <div className="s-row">
          <div className="s-row-copy">
            <span>Connection state</span>
          </div>
          <div className="s-row-control">
            <Badge tone={(tones as Record<string, 'success' | 'warning' | 'danger'>)[status]}>
              {status[0].toUpperCase() + status.slice(1)}
            </Badge>
          </div>
        </div>
      </Group>
    </>
  );
}
