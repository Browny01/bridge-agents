import { memo, useEffect, useState } from 'react';
import { Download, FileText, ImageOff, LoaderCircle, RotateCw, TriangleAlert } from 'lucide-react';
import { Button } from '@bridge/ui';
import type { AgentProvider, MessageAttachment } from '@bridge/core';
import { readImage } from '../lib/artifactCache';
import { useBridge } from '../lib/store';
import { WorkspaceDialog } from './WorkspaceDialog';
export function artifactPaths(text: string): string[] {
  return [
    ...new Set(
      text.match(
        new RegExp(
          String.raw`(?<![/A-Za-z0-9])/(?!/)(?:[^\s<>\x60"'()[\]]+/)*[^\s<>\x60"'()[\]]+\.(?:png|jpe?g|webp|gif|pdf|csv|txt|zip|md|docx|xlsx)`,
          'gi',
        ),
      ) ?? [],
    ),
  ].slice(0, 12);
}
export function visibleMessage(text: string) {
  let result = text.replace(/!\[[^\]]*\]\(\/[^)]+\)/g, '');
  for (const path of artifactPaths(text)) {
    result = result
      .replaceAll(`MEDIA:${path}`, '')
      .replaceAll(`](${path})`, ']')
      .replaceAll(`![${path.split('/').at(-1)}](${path})`, '')
      .replaceAll(path, '');
  }
  return result.replace(/!\[[^\]]*\]\(\/[^)]+\)/g, '').trim();
}
export function AttachmentPreview({
  url,
  name,
  thumb,
}: {
  url: string;
  name: string;
  thumb?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [state, setState] = useState<'loading' | 'ready' | 'error'>('loading');
  return (
    <>
      <button
        className={`image-preview ${thumb ? 'thumb' : ''}`}
        data-state={state}
        onClick={() => setOpen(true)}
        aria-label={`Enlarge ${name}`}
      >
        {state === 'error' ? (
          <span className="image-failed">
            <ImageOff size={18} />
            <small>Couldn't load image</small>
          </span>
        ) : (
          <img
            ref={(img) => {
              // Cached images can finish before React attaches onLoad.
              if (img?.complete && img.naturalWidth && state === 'loading') setState('ready');
            }}
            src={url}
            alt={name}
            decoding="async"
            loading="lazy"
            onLoad={() => setState('ready')}
            onError={() => setState('error')}
          />
        )}
      </button>
      {open && (
        <WorkspaceDialog title={name} description="Image preview" onClose={() => setOpen(false)}>
          <div className="popup-body">
            <img className="enlarged-image" src={url} alt={name} />
          </div>
        </WorkspaceDialog>
      )}
    </>
  );
}
function formatSize(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}
export { formatSize };
function Artifact({ path, profileOverride }: { path: string; profileOverride?: string }) {
  const provider = useBridge((s) => s.provider),
    currentProfile = useBridge((s) => s.profile),
    activeSession = useBridge((s) => s.activeId);
  const profile = profileOverride ?? currentProfile,
    session = profileOverride ? undefined : activeSession;
  const [url, setUrl] = useState(''),
    [error, setError] = useState(''),
    [busy, setBusy] = useState(false);
  const image = /\.(png|jpe?g|gif|webp)$/i.test(path),
    name = path.split('/').at(-1)!;
  useEffect(() => {
    let current = true;
    setUrl('');
    setError('');
    if (!image || !provider?.readArtifact) return;
    setBusy(true);
    void readImage(provider, path, profile, session)
      .then((data) => {
        if (current) setUrl(data);
      })
      .catch((e) => {
        if (current) setError(String(e));
      })
      .finally(() => {
        if (current) setBusy(false);
      });
    return () => {
      current = false;
    };
  }, [path, provider, profile, session, image]);
  function retry() {
    if (!image) return void download();
    setError('');
    setBusy(true);
    if (provider)
      void readImage(provider, path, profile, session)
        .then(setUrl)
        .catch((e) => setError(String(e)))
        .finally(() => setBusy(false));
  }
  async function download() {
    setBusy(true);
    setError('');
    try {
      const data = url || (await provider?.readArtifact?.(path, profile, session));
      if (!data) throw Error('File unavailable');
      const a = document.createElement('a');
      a.href = data;
      a.download = name;
      a.click();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="artifact">
      {image && !url && !error ? (
        <div className="image-skeleton" role="img" aria-busy="true" aria-label={`Loading ${name}`}>
          <LoaderCircle className="spin" size={18} />
        </div>
      ) : image && url ? (
        <>
          <div className="image-frame">
            <AttachmentPreview url={url} name={name} />
            <button
              className="image-download"
              aria-label={`Download ${name}`}
              disabled={busy}
              onClick={() => void download()}
            >
              <Download size={16} />
            </button>
          </div>
          <span className="image-name">{name}</span>
        </>
      ) : (
        <div
          className={`file-card file-${name.split('.').at(-1)?.toLowerCase()}`}
          data-failed={error ? '' : undefined}
        >
          <span className="file-type">
            {error ? <TriangleAlert size={24} /> : <FileText size={24} />}
            <small>{name.split('.').at(-1)?.toUpperCase()}</small>
          </span>
          <span>
            <strong>{name}</strong>
            <small role={error ? 'alert' : undefined}>
              {error
                ? image
                  ? "Couldn't load image"
                  : "Couldn't download file"
                : image
                  ? 'Image'
                  : `${name.split('.').at(-1)?.toUpperCase()} document`}
            </small>
          </span>
          {error ? (
            <Button variant="secondary" disabled={busy} onClick={retry}>
              <RotateCw size={14} /> Retry
            </Button>
          ) : (
            <button
              className="icon-button file-download"
              aria-label={`Download ${name}`}
              disabled={busy || !provider?.readArtifact}
              onClick={() => void download()}
            >
              {busy ? <LoaderCircle className="spin" size={19} /> : <Download size={21} />}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
export const Artifacts = memo(function Artifacts({
  text,
  profileOverride,
}: {
  text: string;
  profileOverride?: string;
}) {
  const paths = artifactPaths(text);
  if (!paths.length) return null;
  return (
    <div className="artifacts">
      {paths.map((path) => (
        <Artifact key={path} path={path} profileOverride={profileOverride} />
      ))}
    </div>
  );
});

// Object URLs for stored files, per connection, so scrolling back doesn't download again.
const storedUrls = new WeakMap<AgentProvider, Map<string, Promise<string>>>();
function storedUrl(provider: AgentProvider, handle: string, mime: string) {
  if (!provider.file) return Promise.reject(Error('File unavailable'));
  let urls = storedUrls.get(provider);
  if (!urls) storedUrls.set(provider, (urls = new Map()));
  const key = `${handle} ${mime}`;
  let url = urls.get(key);
  if (!url) {
    url = provider.file(handle, mime);
    urls.set(key, url);
    url.catch(() => urls.delete(key));
  }
  return url;
}
/** A file stored by the runtime: an attachment the user sent or a file the agent shared. */
export function StoredFile({ file, compact }: { file: MessageAttachment; compact?: boolean }) {
  const provider = useBridge((s) => s.provider);
  const [url, setUrl] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const mime = file.mime ?? 'application/octet-stream';
  const thumb = file.thumb ?? (/^image\/(png|jpeg|gif|webp)$/.test(mime) ? file.handle : undefined);
  const ext = file.name.includes('.') ? file.name.split('.').at(-1)!.toUpperCase() : 'FILE';
  useEffect(() => {
    if (!thumb || !provider) return;
    let live = true;
    storedUrl(provider, thumb, file.thumb ? 'image/jpeg' : mime).then(
      (u) => live && setUrl(u),
      (e) => live && setError(String(e)),
    );
    return () => {
      live = false;
    };
  }, [provider, thumb, file.thumb, mime, attempt]);
  async function download() {
    if (!provider || !file.handle) return;
    setBusy(true);
    setError('');
    try {
      const a = document.createElement('a');
      a.href = await storedUrl(provider, file.handle, mime);
      a.download = file.name;
      a.click();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  if (thumb && !error)
    return url ? (
      <div className="artifact">
        <div className="image-frame">
          <AttachmentPreview url={url} name={file.name} />
          <button
            className="image-download"
            aria-label={`Download ${file.name}`}
            disabled={busy}
            onClick={() => void download()}
          >
            <Download size={16} />
          </button>
        </div>
      </div>
    ) : (
      <div
        className="image-skeleton"
        role="img"
        aria-busy="true"
        aria-label={`Loading ${file.name}`}
      >
        <LoaderCircle className="spin" size={18} />
      </div>
    );
  if (compact)
    return (
      <button
        className="file-chip"
        onClick={() => void download()}
        disabled={busy}
        aria-label={`Download ${file.name}`}
      >
        {busy ? <LoaderCircle className="spin" size={18} /> : <FileText size={18} />}
        <span>{file.name}</span>
      </button>
    );
  return (
    <div className="artifact">
      <div className={`file-card file-${ext.toLowerCase()}`} data-failed={error ? '' : undefined}>
        <span className="file-type">
          {error ? <TriangleAlert size={24} /> : <FileText size={24} />}
          <small>{ext}</small>
        </span>
        <span>
          <strong>{file.name}</strong>
          <small role={error ? 'alert' : undefined}>
            {error
              ? thumb
                ? "Couldn't load image"
                : "Couldn't download file"
              : file.size !== undefined
                ? formatSize(file.size)
                : `${ext} file`}
          </small>
        </span>
        {error ? (
          <Button
            variant="secondary"
            disabled={busy}
            onClick={() => {
              setError('');
              if (thumb) setAttempt(attempt + 1);
              else void download();
            }}
          >
            <RotateCw size={14} /> Retry
          </Button>
        ) : (
          <button
            className="icon-button file-download"
            aria-label={`Download ${file.name}`}
            disabled={busy || !provider?.file}
            onClick={() => void download()}
          >
            {busy ? <LoaderCircle className="spin" size={19} /> : <Download size={21} />}
          </button>
        )}
      </div>
    </div>
  );
}
