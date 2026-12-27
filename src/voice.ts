// O que a janelinha de voz, as configurações e a janela principal trocam com o Rust.
export type VoiceAction = "up" | "down" | "open" | "logs" | "screen";
export type VoiceCmd = { action: VoiceAction; project: number | null; screen: string | null };
export type VoiceAnswer = { kind: "do"; cmd: VoiceCmd } | { kind: "ask"; options: VoiceCmd[] } | { kind: "project" | "later" | "nothing" };
export type VoiceView =
  | { phase: "idle" | "thinking" }
  | { phase: "listening"; hold: boolean }
  | { phase: "heard"; said: string[]; answer: VoiceAnswer; names: [number, string][] }
  | { phase: "problem"; text: string };
export type VoiceStatus = { on: boolean; keys: string; supported: boolean; wayland: boolean; ready: boolean; error: string; installing: boolean; seen: number; total: number };
