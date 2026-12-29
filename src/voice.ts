// O que a janelinha de voz, as configurações e a janela principal trocam com o Rust.
export type VoiceAction = "up" | "down" | "open" | "logs" | "screen" | "branch" | "start" | "stop";
export type VoiceBranch = { name: string; remote: boolean };
export type VoiceCmd = { action: VoiceAction; project: number | null; screen: string | null; branch: VoiceBranch | null; task: number | null };
export type VoiceAnswer =
  | { kind: "do"; cmd: VoiceCmd }
  | { kind: "ask"; options: VoiceCmd[] }
  | { kind: "nobranch"; project: number }
  | { kind: "project" | "idle" | "notask" | "nothing" };
export type VoicePlace = { project: number; branch: string; files: number; blocked: string };
export type VoiceHeard = {
  phase: "heard";
  said: string[];
  answer: VoiceAnswer;
  names: [number, string][];
  tasks: [number, string][];
  places: VoicePlace[];
  fixable: boolean;
  teach: [number, string[]] | null;
  help: boolean;
};
export type VoiceView = { phase: "idle" | "thinking" } | { phase: "listening"; hold: boolean } | VoiceHeard | { phase: "problem"; text: string };
export type VoiceStatus = {
  on: boolean;
  keys: string;
  lang: "pt" | "en";
  help: boolean;
  supported: boolean;
  wayland: boolean;
  ready: boolean;
  error: string;
  installing: boolean;
  seen: number;
  total: number;
  aliases: { name: string; project: number }[];
  projects: [number, string][];
  helper: string;
};
