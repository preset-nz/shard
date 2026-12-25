import { AgentFields } from '@preset.nz/agent-kit';
import { PropertyPanel } from '@preset.nz/facets';
import { useId } from 'react';
import type { MappingsView } from '@/audio';
import { ControllersPanel } from '@/components/ControllersPanel';
import type { ParamRowContext } from '@/components/ParamRow';
import { Checkbox } from '@/components/ui/checkbox';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { agentApi, setAgentEnabled } from '@/lib/agent';

import { type ParamValues, scopeKeyFor } from '@/scope';

/**
 * Settings, on Cmd+,. Today it holds the tape's feel: how long the brake and a
 * reverse flick take (Georg, 2026-09-14). Brake and reverse themselves stay
 * on the header, because they are played.
 *
 * The values are still the patch's own. Roadmap row 4 makes them app-wide
 * defaults a patch can override, once the shared preferences store exists.
 *
 * Controllers are app-wide already: the MIDI devices seen and the controls
 * learned from them, in `controllers.json`.
 */
export function SettingsDialog({
  open,
  onOpenChange,
  values,
  ctx,
  midi,
  onError,
  aiOk,
  agentOn,
  onAgentOn,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  values: ParamValues;
  ctx: ParamRowContext;
  midi: MappingsView;
  onError: (message: string) => void;
  /** Whether this platform has AI at all; without it there is no Labs section. */
  aiOk: boolean;
  /** Labs: the agent switch, as Rust holds it. */
  agentOn: boolean;
  onAgentOn: (on: boolean) => void;
}) {
  const agentSwitchId = useId();
  const switchAgent = (next: boolean) => {
    setAgentEnabled(next).then(onAgentOn, (e) => onError(String(e)));
  };
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>Settings</DialogTitle>
          <DialogDescription>
            Tape feel is saved with the patch for now. Controllers and the agent's model belong to
            this Mac.
          </DialogDescription>
        </DialogHeader>
        <div className="-mx-3">
          <div className="px-3 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
            Tape
          </div>
          <PropertyPanel scopeKey={scopeKeyFor('tape')} selection={values} ctx={ctx} />
          <div className="mt-4 px-3 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
            Controllers
          </div>
          <div className="mt-1">
            <ControllersPanel open={open} midi={midi} onError={onError} />
          </div>
          {aiOk && (
            <>
              <div className="mt-4 px-3 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
                Labs
              </div>
              <div className="mt-1 flex items-start gap-2 px-3 text-xs">
                <Checkbox
                  id={agentSwitchId}
                  className="mt-0.5"
                  checked={agentOn}
                  onCheckedChange={(v) => switchAgent(v === true)}
                />
                <div>
                  <label htmlFor={agentSwitchId}>Enable Shard agent</label>
                  <p className="text-muted-foreground">
                    A local model writes patterns into the session. Needs a model server such as
                    oMLX or LM Studio.
                  </p>
                </div>
              </div>
              {agentOn && (
                <>
                  <AgentFields api={agentApi} open={open} onError={onError} />
                  {/* mt-2 is the gap the package's fields keep between themselves. */}
                  <p className="mt-2 px-3 text-xs text-muted-foreground">
                    Sampling: Qwen&apos;s recommended values (edit agent.json to change them)
                  </p>
                </>
              )}
            </>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}
