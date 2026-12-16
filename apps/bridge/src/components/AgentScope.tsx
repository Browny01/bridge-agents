import * as Dropdown from '@radix-ui/react-dropdown-menu';
import { Check, ChevronDown } from 'lucide-react';
import { useBridge } from '../lib/store';
import { BotAvatar } from './Brand';
import './settings-extras.css';

/** Settings pages that follow the selected agent (the rest are global). */
export const agentScopedSections = ['capabilities', 'mcp', 'memory', 'tasks', 'logs'];

/** Avatar + name menu that changes which agent an agent-scoped Settings page manages. */
export function AgentScopeSwitcher() {
  const profiles = useBridge((s) => s.profiles);
  const profile = useBridge((s) => s.profile);
  const setProfile = useBridge((s) => s.setProfile);
  const current = profiles.find((p) => p.id === profile);
  if (!profiles.length) return null;
  return (
    <div className="agent-scope">
      <span>Managing agent</span>
      <Dropdown.Root>
        <Dropdown.Trigger asChild>
          <button type="button" className="agent-scope-trigger" aria-label="Switch agent">
            <BotAvatar id={profile} small appearance={current?.appearance} />
            {current?.name ?? profile}
            <ChevronDown size={14} aria-hidden="true" />
          </button>
        </Dropdown.Trigger>
        <Dropdown.Portal>
          <Dropdown.Content className="dropdown-content" sideOffset={6} align="end">
            {profiles.map((p) => (
              <Dropdown.Item key={p.id} onSelect={() => void setProfile(p.id)}>
                <BotAvatar id={p.id} small appearance={p.appearance} />
                <span>{p.name}</span>
                {p.id === profile && <Check size={15} />}
              </Dropdown.Item>
            ))}
          </Dropdown.Content>
        </Dropdown.Portal>
      </Dropdown.Root>
    </div>
  );
}
