import type { ParamInfo } from '@/audio';
import { type AddChoice, AddMenu } from '@/components/AddMenu';
import { NodeCard } from '@/components/NodeCard';
import type { ParamRowContext } from '@/components/ParamRow';
import type { NodeInfo, ParamValues } from '@/scope';

/**
 * The selected track's own effects, at the foot of its card in the inspector
 * (epic 65): the lanes' + menu, and a row for each in the order they run, the
 * card a patch's effect has. A row opens the effect's controls under the
 * card. Moving and removing are the Effect menu's, on the open one.
 */
export function TrackEffects({
  chain,
  choices,
  openId,
  defs,
  values,
  ctx,
  onAdd,
  onOpen,
  onError,
  onNote,
}: {
  /** First to run first. */
  chain: NodeInfo[];
  choices: AddChoice<string>[];
  /** The node id of the one whose controls are open. */
  openId: string | null;
  defs: ParamInfo[];
  values: ParamValues;
  ctx: ParamRowContext;
  onAdd: (kind: string) => void;
  onOpen: (id: string) => void;
  onError: (message: string | null) => void;
  onNote: (message: string | null) => void;
}) {
  return (
    <section aria-label="Effects" className="mt-2 border-t border-border pt-1.5">
      <div className="flex items-center justify-between text-xs text-muted-foreground">
        <span>Effects</span>
        <AddMenu title="Add an effect" choices={choices} onAdd={onAdd} />
      </div>
      {chain.length > 0 && (
        <div className="mt-1.5 flex flex-col gap-1.5">
          {chain.map((node) => (
            <NodeCard
              key={node.id}
              node={node}
              defs={defs}
              values={values}
              ctx={ctx}
              selected={node.id === openId}
              onSelect={() => onOpen(node.id)}
              onError={onError}
              onNote={onNote}
              // Presets are the patch's: nothing here applies one.
              onPresetApplied={() => {}}
            />
          ))}
        </div>
      )}
    </section>
  );
}
