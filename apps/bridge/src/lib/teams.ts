import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import { runTeam, type HubAgent, type Team, type TeamRun } from '@bridge/agents';
import { connectedAgents } from './store';

type Ask = {
  id: string;
  teamId: string;
  from: string;
  to: string;
  task: string;
  resolve: (ok: boolean) => void;
};
interface TeamsState {
  teams: Team[];
  /** Run state lives in memory only; results are not written to storage. */
  runs: Record<string, TeamRun | undefined>;
  asks: Ask[];
  save: (team: Team) => void;
  remove: (id: string) => void;
  start: (team: Team, goal: string) => Promise<void>;
  stop: (teamId: string) => void;
  clear: (teamId: string) => void;
  answer: (id: string, ok: boolean) => void;
}
const controllers = new Map<string, AbortController>();

export const useTeams = create<TeamsState>()(
  persist(
    (set, get) => ({
      teams: [],
      runs: {},
      asks: [],
      save: (team) =>
        set((s) => ({
          teams: s.teams.some((t) => t.id === team.id)
            ? s.teams.map((t) => (t.id === team.id ? team : t))
            : [...s.teams, team],
        })),
      remove: (id) => {
        controllers.get(id)?.abort();
        set((s) => ({
          teams: s.teams.filter((t) => t.id !== id),
          runs: { ...s.runs, [id]: undefined },
        }));
      },
      start: async (team, goal) => {
        if (controllers.has(team.id)) return;
        const controller = new AbortController();
        controllers.set(team.id, controller);
        const agents: HubAgent[] = connectedAgents();
        const label = (key: string) => agents.find((a) => a.key === key)?.label ?? key;
        set((s) => ({
          runs: {
            ...s.runs,
            [team.id]: {
              id: 'pending',
              teamId: team.id,
              goal,
              status: 'planning',
              steps: [],
              turns: [],
              final: '',
              startedAt: Date.now(),
            },
          },
        }));
        try {
          await runTeam({
            team,
            goal,
            agents,
            signal: controller.signal,
            onUpdate: (run) => set((s) => ({ runs: { ...s.runs, [team.id]: run } })),
            confirmAsk: (from, to, task) =>
              new Promise<boolean>((resolve) => {
                const ask: Ask = {
                  id: crypto.randomUUID(),
                  teamId: team.id,
                  from: label(from.key),
                  to: label(to.key),
                  task,
                  resolve,
                };
                set((s) => ({ asks: [...s.asks, ask] }));
                controller.signal.addEventListener('abort', () => get().answer(ask.id, false), {
                  once: true,
                });
              }),
          });
        } finally {
          controllers.delete(team.id);
          set((s) => ({ asks: s.asks.filter((a) => a.teamId !== team.id) }));
        }
      },
      stop: (teamId) => controllers.get(teamId)?.abort(),
      clear: (teamId) => set((s) => ({ runs: { ...s.runs, [teamId]: undefined } })),
      answer: (id, ok) => {
        const ask = get().asks.find((a) => a.id === id);
        if (!ask) return;
        set((s) => ({ asks: s.asks.filter((a) => a.id !== id) }));
        ask.resolve(ok);
      },
    }),
    { name: 'bridge.teams.v1', partialize: ({ teams }) => ({ teams }) },
  ),
);
export const newTeam = (): Team => ({
  id: crypto.randomUUID(),
  name: 'New team',
  lead: '',
  members: [],
  mode: 'plan',
  rounds: 2,
  peerAsk: 'ask',
});
