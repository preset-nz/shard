import { Icons } from '@preset.nz/ux-kit';
import type { ReactNode } from 'react';

/**
 * The line over a half of the Track view (epic 64): the chevron that folds it
 * away, its name, and whatever it carries at the right.
 */
export function PaneHeader({
  title,
  detail,
  what,
  collapsed,
  onCollapsed,
  children,
}: {
  title: string;
  /** Said dimmer after the name: a drums track's "Kit". */
  detail?: string;
  /** The half, as the tooltip names it: "the song". */
  what: string;
  collapsed: boolean;
  onCollapsed: (collapsed: boolean) => void;
  children?: ReactNode;
}) {
  const Caret = collapsed ? Icons.CaretRightIcon : Icons.CaretDownIcon;
  const label = `${collapsed ? 'Show' : 'Collapse'} ${what}`;
  return (
    <div className="flex h-[30px] shrink-0 items-center gap-1.5 border-b border-border">
      <button
        type="button"
        aria-label={label}
        aria-expanded={!collapsed}
        title={label}
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => onCollapsed(!collapsed)}
        className="-ml-0.5 rounded-sm p-0.5 text-muted-foreground hover:text-foreground"
      >
        <Caret size={11} />
      </button>
      <h2 className="min-w-0 flex-1 truncate text-[11px] font-semibold tracking-[.05em] text-foreground uppercase">
        {title}
        {detail && <span className="text-muted-foreground"> · {detail}</span>}
      </h2>
      {children}
    </div>
  );
}
