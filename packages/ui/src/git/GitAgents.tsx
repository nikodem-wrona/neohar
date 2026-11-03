// The agents of the worktree in the top bar of the Git view: one mark for each agent whose pane
// folder is in the worktree, with its harness and its state, green while it works and amber while
// it waits for you. A click shows its pane. A write under a working agent asks first (the core
// decides), so these marks say before a switch who works here.

import type { GitAgent } from '@neohar/transport';
import { Button } from '../components/ui/button';
import { harnessName } from '../agents/badge';
import { agentLabel, agentStateWord, agentTone } from './model';

/** The marks that the bar shows; the others are in the title of the last mark. */
const SHOWN = 3;

export function GitAgents(props: { agents: readonly GitAgent[]; onShow: (pane: string) => void }) {
  const agents = props.agents;
  if (agents.length === 0) return null;
  const rest = agents.slice(SHOWN);
  return (
    <span className="git-agents" role="group" aria-label="Agents in this worktree">
      {agents.slice(0, SHOWN).map((agent) => (
        <Button
          key={agent.run}
          variant="ghost"
          size="xs"
          className="git-agent h-6 gap-[0.75ch] px-2 text-sm font-normal"
          data-tone={agentTone(agent.state)}
          title={`Show the pane of ${agentLabel(agent)}`}
          onClick={() => props.onShow(agent.pane)}
        >
          <span className="git-agent-dot" data-tone={agentTone(agent.state)} aria-hidden="true" />
          <span className="font-semibold">{harnessName(agent.harness)}</span>
          <span className="text-muted-foreground">{agentStateWord(agent.state)}</span>
        </Button>
      ))}
      {rest.length > 0 ? (
        <span className="git-agents-more" title={rest.map(agentLabel).join(', ')}>
          +{rest.length}
        </span>
      ) : null}
    </span>
  );
}
