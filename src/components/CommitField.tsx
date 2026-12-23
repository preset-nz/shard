import { useRef } from 'react';

/**
 * A field that commits once, on Enter or on leaving it, and not at all after
 * Escape. It shows `value` again whenever that changes.
 */
export function CommitField({
  value,
  label,
  title,
  className,
  autoFocus = false,
  onCommit,
  onDone,
}: {
  value: string;
  label: string;
  title?: string;
  className: string;
  autoFocus?: boolean;
  /** The new text, only when it differs from `value`. */
  onCommit: (text: string) => void;
  /** The field was left, whether or not anything was committed. */
  onDone?: () => void;
}) {
  const cancelled = useRef(false);
  return (
    <input
      key={value}
      size={Math.max(value.length, 2)}
      // biome-ignore lint/a11y/noAutofocus: the field exists because the person asked to rename
      autoFocus={autoFocus}
      defaultValue={value}
      aria-label={label}
      title={title}
      onFocus={(e) => {
        cancelled.current = false;
        e.currentTarget.select();
      }}
      onBlur={(e) => {
        const text = e.currentTarget.value.trim();
        e.currentTarget.value = value;
        if (!cancelled.current && text !== value) onCommit(text);
        onDone?.();
      }}
      onKeyDown={(e) => {
        if (e.key !== 'Enter' && e.key !== 'Escape') return;
        e.preventDefault();
        e.stopPropagation();
        cancelled.current = e.key === 'Escape';
        e.currentTarget.blur();
      }}
      className={`field-sizing-content min-w-6 rounded-sm border bg-transparent px-1 text-xs text-foreground outline-none focus-visible:border-ring ${className}`}
    />
  );
}
