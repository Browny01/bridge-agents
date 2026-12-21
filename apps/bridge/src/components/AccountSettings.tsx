import { Billing } from './Billing';
import { SharedAgents } from './SharedAgents';
import { useState, type FormEvent } from 'react';
import { ChevronDown, ImageUp } from 'lucide-react';
import { Group, Row } from './settings-ui';
import { Badge, Button, SegmentedTabs } from '@bridge/ui';
import './settings-extras.css';
import {
  accountEmailStatus,
  verifyAccountEmail,
  resetAccountPassword,
  claimPairing,
  issuePairing,
  signInAccount,
  accountSupported,
  hostedAccountOrigin,
  leaveAccount,
  listAccountDevices,
  revokeAccountDevice,
  type AccountDevice,
  parsePairing,
  useAccount,
} from '../lib/account';
import { useBridge } from '../lib/store';

export function AccountSettings() {
  const account = useAccount();
  const connections = useBridge((s) => s.connections);
  const [shareOrigin, setShareOrigin] = useState('');
  const shareable = connections.filter(
    (c) =>
      !c.local &&
      c.url.startsWith('https:') &&
      !account.hosts.some((host) => host.origin === c.url) &&
      c.url.length <= 120,
  );
  const [server, setServer] = useState(hostedAccountOrigin);
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [invite, setInvite] = useState('');
  const [creating, setCreating] = useState(false);
  const [mode, setMode] = useState<'signin' | 'pair'>('signin');
  const [qrName, setQrName] = useState('');
  const [dragging, setDragging] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [pairing, setPairing] = useState<{ code: string; expires: number; image: string }>();
  const [incoming, setIncoming] = useState('');
  const [emailMode, setEmailMode] = useState<'verify' | 'reset'>();
  const [emailCode, setEmailCode] = useState('');
  const [emailSent, setEmailSent] = useState(false);
  const [notice, setNotice] = useState('');
  const [verified, setVerified] = useState(false);
  function openEmail(mode: 'verify' | 'reset') {
    setEmailCode('');
    setEmailSent(false);
    setPassword('');
    setError('');
    setNotice('');
    setEmailMode(mode);
  }
  async function submitEmail(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError('');
    setNotice('');
    try {
      if (emailMode === 'verify') {
        const status = await accountEmailStatus();
        if (status.verified) {
          setVerified(true);
          setNotice('Your account email is verified.');
          setEmailMode(undefined);
          return;
        }
        if (!status.emailAvailable) throw new Error('Account email delivery is unavailable.');
        await verifyAccountEmail(email, emailSent ? emailCode : undefined);
      } else {
        await resetAccountPassword(
          server.trim(),
          email,
          emailSent ? emailCode : undefined,
          password,
        );
      }
      if (!emailSent) {
        setEmailSent(true);
        setNotice('If the address is eligible, a security code will arrive by email.');
      } else {
        setNotice(
          emailMode === 'verify'
            ? 'Your account email is verified.'
            : 'Password updated. Sign in with your new password.',
        );
        setVerified(emailMode === 'verify');
        setEmailMode(undefined);
        setEmailCode('');
        setPassword('');
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }
  const [deviceName, setDeviceName] = useState('');
  const [devices, setDevices] = useState<AccountDevice[]>();
  async function manageDevices(id?: string) {
    setError('');
    setBusy(true);
    try {
      if (id) {
        await revokeAccountDevice(id);
        setPairing(undefined);
      }
      setDevices(await listAccountDevices());
    } catch (err) {
      setError(
        String(err) === 'account_session_invalid'
          ? 'Refresh your sign-in and try again.'
          : String(err),
      );
    } finally {
      setBusy(false);
    }
  }

  async function createPairing() {
    setBusy(true);
    setError('');
    try {
      const [issued, qr] = await Promise.all([issuePairing(), import('qrcode')]);
      setPairing({ ...issued, image: await qr.toDataURL(issued.code, { width: 240 }) });
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }
  async function readPairing(file: File) {
    if (file.size > 12 * 1024 * 1024 || !file.type.startsWith('image/')) {
      setError('Choose a QR code image under 12 MB.');
      return;
    }
    setError('');
    const url = URL.createObjectURL(file);
    try {
      const image = new Image();
      image.src = url;
      await image.decode();
      const shrink = Math.min(1, 1600 / Math.max(image.naturalWidth, image.naturalHeight));
      const canvas = document.createElement('canvas');
      canvas.width = Math.max(1, Math.round(image.naturalWidth * shrink));
      canvas.height = Math.max(1, Math.round(image.naturalHeight * shrink));
      const context = canvas.getContext('2d');
      if (!context) throw new Error('Could not read the QR image');
      context.drawImage(image, 0, 0, canvas.width, canvas.height);
      const { default: scan } = await import('jsqr');
      const decoded = scan(
        context.getImageData(0, 0, canvas.width, canvas.height).data,
        canvas.width,
        canvas.height,
      );
      if (!decoded)
        throw new Error('No QR code found. Crop the image around the pairing code and try again.');
      setServer(parsePairing(decoded.data).origin);
      setIncoming(decoded.data);
      setQrName(file.name);
    } catch (err) {
      setError(String(err));
    } finally {
      URL.revokeObjectURL(url);
    }
  }
  async function pair() {
    setBusy(true);
    setError('');
    try {
      const code = incoming.trim();
      const { origin } = parsePairing(code);
      if (server.trim().replace(/\/$/, '') !== origin)
        throw new Error(
          'Confirm the account server origin shown in the pairing code before pairing.',
        );
      await claimPairing(code);
      setIncoming('');
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }
  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError('');
    try {
      await signInAccount(
        server.trim(),
        email,
        password,
        creating ? invite.trim() : undefined,
        deviceName.trim() || undefined,
      );
      setPassword('');
      setInvite('');
      setVerified(false);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }
  return (
    <>
      <h2>Bridge Account</h2>
      <p className="s-lead">
        Use an optional account to sync appearance and chat preferences between devices.
      </p>
      {!accountSupported ? (
        <Group title="Account">
          <Row title="Sign in" hint="Open the native Bridge app to use an account.">
            <Badge>Desktop app</Badge>
          </Row>
        </Group>
      ) : emailMode ? (
        <form className="connection-form" onSubmit={(e) => void submitEmail(e)}>
          <h3>{emailMode === 'verify' ? 'Verify your account email' : 'Reset your password'}</h3>
          <label>
            Account email
            <input
              type="email"
              required
              disabled={emailSent}
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              autoComplete="email"
              maxLength={254}
            />
          </label>
          {emailMode === 'reset' && !emailSent && (
            <label>
              Account server
              <input
                type="url"
                required
                value={server}
                onChange={(e) => setServer(e.target.value)}
              />
            </label>
          )}
          {emailSent && (
            <label>
              Email code
              <input
                required
                value={emailCode}
                onChange={(e) => setEmailCode(e.target.value)}
                autoComplete="one-time-code"
                pattern="[A-Fa-f0-9]{32}"
                maxLength={32}
              />
            </label>
          )}
          {emailSent && emailMode === 'reset' && (
            <>
              <label>
                New password
                <input
                  type="password"
                  required
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  autoComplete="new-password"
                  minLength={12}
                  maxLength={128}
                />
              </label>
              <p>
                Resetting signs out every device and clears the old encrypted copy of your synced
                preferences and shared gateway addresses.
              </p>
            </>
          )}
          <div>
            <Button type="submit" variant="primary" disabled={busy}>
              {emailSent
                ? emailMode === 'verify'
                  ? 'Verify email'
                  : 'Reset password'
                : 'Send code'}
            </Button>
            <Button
              type="button"
              variant="ghost"
              disabled={busy}
              onClick={() => {
                setEmailMode(undefined);
                setNotice('');
                setPassword('');
                setError('');
              }}
            >
              Back
            </Button>
          </div>
        </form>
      ) : account.origin ? (
        <>
          <Group title="Sync">
            <Row title="Appearance sync" hint={`Enabled on ${account.origin}.`}>
              <Button disabled={busy} onClick={() => void createPairing()}>
                Pair another device
              </Button>
            </Row>
            {pairing && (
              <div className="s-row-expand connection-form">
                <img
                  src={pairing.image}
                  width={240}
                  height={240}
                  alt="Bridge account pairing QR code"
                />
                <p>Single use. Expires at {new Date(pairing.expires).toLocaleTimeString()}.</p>
                <Button
                  onClick={async () => {
                    try {
                      await navigator.clipboard.writeText(pairing.code);
                    } catch {
                      setError(
                        'Could not copy the pairing code. Upload a photo of the QR code on the other device.',
                      );
                    }
                  }}
                >
                  Copy pairing code
                </Button>
              </div>
            )}
          </Group>
          <Billing key={account.origin} />
          <Group title="Account security">
            <Row title="Account email" hint={verified ? 'Email verified' : 'Not verified yet.'}>
              {verified ? (
                <Badge tone="success">Verified</Badge>
              ) : (
                <Button variant="ghost" disabled={busy} onClick={() => openEmail('verify')}>
                  Verify account email
                </Button>
              )}
            </Row>
          </Group>
          {account.relayAvailable && <SharedAgents />}
          <Group title="Signed-in devices">
            <Row
              title="Devices"
              hint="Revoking a device stops relay access but does not rotate the key. After device loss, reset your password and pair trusted devices again."
            >
              <Button variant="ghost" disabled={busy} onClick={() => void manageDevices()}>
                {devices ? 'Refresh devices' : 'Show devices'}
              </Button>
            </Row>
            {devices?.map((device) => (
              <Row
                key={device.id}
                title={device.name}
                hint={
                  device.current
                    ? 'This device'
                    : 'Expires ' + new Date(device.expires).toLocaleDateString()
                }
              >
                {!device.current && (
                  <Button
                    variant="ghost"
                    disabled={busy}
                    onClick={() => void manageDevices(device.id)}
                  >
                    Revoke access
                  </Button>
                )}
              </Row>
            ))}
          </Group>
          <Group
            title="Shared gateways"
            description="Share a gateway address with your other devices. Enter its session token separately when adding it there."
          >
            {account.hosts.map((host) => (
              <Row key={host.origin} title={host.name} hint={host.origin}>
                <Button
                  variant="ghost"
                  onClick={async () => {
                    try {
                      await navigator.clipboard.writeText(host.origin);
                    } catch {
                      setError('Could not copy the gateway origin.');
                    }
                  }}
                >
                  Copy address
                </Button>
                <Button
                  variant="ghost"
                  onClick={() =>
                    useAccount.setState({
                      hosts: account.hosts.filter((item) => item.origin !== host.origin),
                    })
                  }
                >
                  Stop sharing
                </Button>
              </Row>
            ))}
            {!!shareable.length && account.hosts.length < 8 ? (
              <div className="s-row-expand connection-form">
                <label>
                  Gateway to share
                  <select value={shareOrigin} onChange={(e) => setShareOrigin(e.target.value)}>
                    <option value="">Choose a gateway</option>
                    {shareable.map((c) => (
                      <option key={c.id} value={c.url}>
                        {c.name}
                      </option>
                    ))}
                  </select>
                </label>
                <Button
                  disabled={!shareOrigin}
                  onClick={() => {
                    const choice = shareable.find((c) => c.url === shareOrigin);
                    if (!choice) return;
                    useAccount.setState({
                      hosts: [
                        ...account.hosts,
                        { origin: choice.url, name: choice.name.slice(0, 80) },
                      ],
                    });
                    setShareOrigin('');
                  }}
                >
                  Share gateway address
                </Button>
              </div>
            ) : (
              !account.hosts.length && <p className="s-row s-empty">No shared gateways yet.</p>
            )}
          </Group>
          <Group title="Session">
            <Row title="Sign out on this device">
              <Button
                disabled={busy}
                onClick={async () => {
                  setBusy(true);
                  try {
                    await leaveAccount();
                    setPairing(undefined);
                    setDevices(undefined);
                  } catch (err) {
                    setError(String(err));
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                Sign out
              </Button>
            </Row>
          </Group>
        </>
      ) : (
        <form
          className="connection-form account-form"
          onSubmit={(e) => {
            e.preventDefault();
            if (mode === 'pair') void pair();
            else void submit(e);
          }}
        >
          <SegmentedTabs
            className="account-modes"
            label="Account method"
            items={[
              { id: 'signin', label: 'Sign in' },
              { id: 'pair', label: 'Pair a device' },
            ]}
            value={mode}
            onChange={(next) => {
              setMode(next);
              setError('');
            }}
          />
          {mode === 'signin' ? (
            <>
              <label>
                Email
                <input
                  type="email"
                  value={email}
                  onChange={(e) => setEmail(e.target.value)}
                  autoComplete="email"
                  placeholder="name@example.com"
                  maxLength={254}
                  required
                />
              </label>
              <label>
                <span className="account-form-label">
                  Password
                  {!creating && (
                    <button type="button" disabled={busy} onClick={() => openEmail('reset')}>
                      Forgot password?
                    </button>
                  )}
                </span>
                <input
                  type="password"
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  autoComplete={creating ? 'new-password' : 'current-password'}
                  placeholder="At least 12 characters"
                  minLength={12}
                  maxLength={128}
                  required
                />
              </label>
              {creating && (
                <label>
                  Registration invite
                  <input
                    type="password"
                    value={invite}
                    onChange={(e) => setInvite(e.target.value)}
                    placeholder="Paste your invite code"
                    required
                  />
                </label>
              )}
              <Button variant="primary" type="submit" disabled={busy}>
                {creating ? 'Create account' : 'Sign in'}
              </Button>
              <Button
                type="button"
                disabled={busy}
                onClick={() => {
                  setCreating(!creating);
                  setPassword('');
                }}
              >
                {creating ? 'Use an existing account' : 'Create an account'}
              </Button>
            </>
          ) : (
            <>
              <label>
                Pairing code
                <input
                  value={incoming}
                  autoComplete="off"
                  placeholder="Paste the code from your other device"
                  onChange={(e) => {
                    setIncoming(e.target.value);
                    setQrName('');
                    try {
                      setServer(parsePairing(e.target.value.trim()).origin);
                    } catch {
                      /* Partial codes are expected while typing. */
                    }
                  }}
                />
              </label>
              <label
                className="account-dropzone"
                data-over={dragging}
                onDragOver={(e) => {
                  e.preventDefault();
                  setDragging(true);
                }}
                onDragLeave={() => setDragging(false)}
                onDrop={(e) => {
                  e.preventDefault();
                  setDragging(false);
                  const file = e.dataTransfer.files[0];
                  if (file) void readPairing(file);
                }}
              >
                <ImageUp size={22} aria-hidden="true" />
                <span>
                  {qrName ? (
                    <strong>{qrName} loaded</strong>
                  ) : (
                    <>
                      <strong>Drop a QR image</strong> or <u>browse</u>
                    </>
                  )}
                </span>
                <input
                  type="file"
                  accept="image/*"
                  aria-label="Upload pairing QR image"
                  onChange={(e) => {
                    const file = e.currentTarget.files?.[0];
                    if (file) void readPairing(file);
                    e.currentTarget.value = '';
                  }}
                />
              </label>
              <Button variant="primary" type="submit" disabled={busy || !incoming.trim()}>
                Pair device
              </Button>
              {!incoming.trim() && (
                <p className="account-hint">
                  Enter a pairing code or drop its QR image to continue.
                </p>
              )}
            </>
          )}
          <details className="account-advanced">
            <summary>
              Advanced
              <ChevronDown size={14} aria-hidden="true" />
            </summary>
            <label>
              Account server
              <input
                type="url"
                value={server}
                onChange={(e) => setServer(e.target.value)}
                required
              />
            </label>
            {mode === 'signin' && (
              <label>
                Device name (optional)
                <input
                  value={deviceName}
                  onChange={(e) => setDeviceName(e.target.value)}
                  placeholder="e.g. Work laptop"
                  maxLength={80}
                />
              </label>
            )}
          </details>
        </form>
      )}
      {notice && <p role="status">{notice}</p>}
      {(error || account.error) && <p role="alert">{error || account.error}</p>}
    </>
  );
}
