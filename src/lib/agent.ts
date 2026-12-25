/**
 * The agent panel's bridge (roadmap row 24): ask a local model for a beat or
 * a line, and it writes tracks into the open session.
 *
 * The model is called from Rust (`src-tauri/src/agent/`), never from here.
 * A reply's writes land together at its end as one undo step, labelled
 * "Agent: <the prompt's first words>", so Cmd+Z takes back the whole reply.
 * The chat is this panel's, for this run of the app only: it is never saved
 * in the document.
 */
import type { AgentApi } from '@preset.nz/agent-kit';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

/** Which limit stopped a reply. */
/** What a running reply is doing: the server loading the model, a request sent with nothing back, reasoning, or text and tool calls arriving. */
export type AgentPhase = 'loading' | 'waiting' | 'thinking' | 'answering';

export type AgentStopReason = 'cancelled' | 'time' | 'tokens' | 'turns' | 'looping';

/**
 * What arrives on `agent://event` while a reply runs. Every reply starts with
 * `start` and ends with exactly one `done`. `stopped` or `error` come just
 * before `done` when the reply didn't finish on its own:
 *
 * - `cancelled` (Stop or Esc), `time`, `tokens` and `turns` apply what was
 *   written before the stop: each write is a whole track, and one undo takes
 *   it all back. `cancelled` is shown as "Stopped".
 * - `error` applies nothing: `done.applied` is false.
 *
 * `done.applied` is false too when the reply wrote nothing, or when the
 * tracks changed while it ran (that comes with an `error`). After an applied
 * reply, read the tracker again.
 */
export type AgentEvent =
  /** `model` is the model asked, or empty when none could be (an `error` follows). */
  | { kind: 'start'; prompt: string; model: string; considered: boolean }
  | { kind: 'text'; delta: string }
  | { kind: 'reasoning'; delta: string }
  | {
      kind: 'tool';
      name: string;
      /** The arguments as the model sent them, or as text when they weren't JSON. */
      args: unknown;
      /** What the model was told: a summary, or `refused: …`. */
      result: string;
      ok: boolean;
    }
  | { kind: 'stopped'; reason: AgentStopReason }
  /** A muted line about what the loop did on its own (a retry without thinking). */
  | { kind: 'note'; text: string }
  | { kind: 'error'; message: string }
  /** The reply changed phase. `model` and `seconds` come only with `loading`: which model, and about how long the server says it takes. */
  | { kind: 'phase'; phase: AgentPhase; model?: string; seconds?: number }
  | { kind: 'done'; applied: boolean; label: string };

export const AGENT_EVENT = 'agent://event';

/**
 * Starts a reply. Quick turns reasoning off (seconds, 60 s at most);
 * `considered` leaves it on (about a minute a track, 4 minutes at most).
 * Refused while a reply is running.
 */
export function agentSend(prompt: string, considered: boolean): Promise<void> {
  return invoke('agent_send', { prompt, considered });
}

/** Stops the running reply. What it wrote so far is applied, as one undo step. */
export function agentCancel(): Promise<void> {
  return invoke('agent_cancel');
}

/** File > Save Agent Session: writes the session and the agent log to a new folder; answers it. */
export function agentDump(): Promise<string> {
  return invoke('agent_dump');
}

/**
 * Puts text on the clipboard, through Rust: `navigator.clipboard` fails
 * silently in the macOS webview. Rejects with a message to show.
 */
export function copyText(text: string): Promise<void> {
  return invoke('copy_text', { text });
}

/**
 * Labs: is the agent switched on? Rust holds the switch and every agent
 * command refuses while it is off; the webview only reads it. Off by default.
 */
export function agentEnabled(): Promise<boolean> {
  return invoke('agent_enabled');
}

/** Switches the agent on or off, and keeps it. Off stops a running reply first. Answers the new state. */
export function setAgentEnabled(enabled: boolean): Promise<boolean> {
  return invoke('set_agent_enabled', { enabled });
}

/** The commands behind the Settings fields for where the model is. */
export const agentApi: AgentApi = {
  servers: () => invoke('agent_servers'),
  models: (baseUrl, apiKey) => invoke('agent_models', { baseUrl, apiKey }),
  settings: () => invoke('agent_settings'),
  setSettings: (settings) => invoke('set_agent_settings', { settings }),
};

/** Calls `on` for every agent event until the returned function is called. */
export function onAgentEvent(on: (e: AgentEvent) => void): Promise<UnlistenFn> {
  return listen<AgentEvent>(AGENT_EVENT, (e) => on(e.payload));
}
