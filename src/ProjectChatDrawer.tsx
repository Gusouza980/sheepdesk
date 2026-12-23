import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  IconAlert,
  IconCheck,
  IconCopy,
  IconGitBranch,
  IconLayers,
  IconLogs,
  IconSparkles,
  IconTrash,
  IconX,
  IconZap,
} from "./Icons";
import Markdown from "./Markdown";
import { tr } from "./i18n";

export type ChatMessage = {
  role: "user" | "assistant";
  content: string;
};

type Props = {
  projectId: number;
  projectName: string;
  branch: string | null;
  close: () => void;
  openSettings: () => void;
};

const quickSuggestions = () => [
  tr.workspace.summarizePendingChanges,
  tr.workspace.investigateLatestErrorsInLogs,
  tr.workspace.explainTheComposeArchitecture,
];

// Histórico mantido em memória por projeto durante a sessão.
const chatHistoryByProject = new Map<number, ChatMessage[]>();

export default function ProjectChatDrawer({ projectId, projectName, branch, close, openSettings }: Props) {
  const [messages, setMessages] = useState<ChatMessage[]>(() => chatHistoryByProject.get(projectId) ?? []);
  const [input, setInput] = useState("");
  const [includeGit, setIncludeGit] = useState(true);
  const [includeLogs, setIncludeLogs] = useState(true);
  const [includeCompose, setIncludeCompose] = useState(true);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState("");
  const [copiedIndex, setCopiedIndex] = useState<number | null>(null);

  const activeProjectRef = useRef(projectId);
  const mountedRef = useRef(true);
  const endRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    activeProjectRef.current = projectId;
    setMessages(chatHistoryByProject.get(projectId) ?? []);
    setError("");
    setCopiedIndex(null);
  }, [projectId]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        close();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [close]);

  useEffect(() => {
    endRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [messages, sending]);

  useEffect(() => {
    inputRef.current?.focus();
  }, [projectId]);

  const sendMessage = useCallback(
    async (rawText?: string) => {
      const text = (rawText ?? input).trim();
      if (!text || sending) return;

      const targetProjectId = projectId;
      const history = chatHistoryByProject.get(targetProjectId) ?? [];
      const userMsg: ChatMessage = { role: "user", content: text };
      const withUser: ChatMessage[] = [...history, userMsg];

      chatHistoryByProject.set(targetProjectId, withUser);
      setMessages(withUser);
      if (rawText === undefined) setInput("");
      setError("");
      setSending(true);

      try {
        const reply = await invoke<string>("ai_project_chat", {
          id: targetProjectId,
          message: text,
          history,
          includeGit,
          includeLogs,
          includeCompose,
        });
        const assistantMsg: ChatMessage = { role: "assistant", content: reply };
        const updated: ChatMessage[] = [...withUser, assistantMsg];
        chatHistoryByProject.set(targetProjectId, updated);
        if (mountedRef.current && activeProjectRef.current === targetProjectId) {
          setMessages(updated);
        }
      } catch (e) {
        if (mountedRef.current && activeProjectRef.current === targetProjectId) {
          setError(String(e));
        }
      } finally {
        if (mountedRef.current && activeProjectRef.current === targetProjectId) {
          setSending(false);
        }
      }
    },
    [input, sending, projectId, includeGit, includeLogs, includeCompose],
  );

  function clearHistory() {
    if (sending) return;
    chatHistoryByProject.delete(projectId);
    setMessages([]);
    setError("");
    setCopiedIndex(null);
  }

  async function copyReply(index: number, content: string) {
    try {
      await navigator.clipboard.writeText(content);
      setCopiedIndex(index);
      window.setTimeout(() => {
        if (mountedRef.current) {
          setCopiedIndex((curr) => (curr === index ? null : curr));
        }
      }, 2000);
    } catch (e) {
      setError(tr.workspace.couldNotCopyResponse(String(e)));
    }
  }

  function handleKeyDown(e: React.KeyboardEvent<HTMLTextAreaElement>) {
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      void sendMessage();
    }
  }

  return (
    <div className="chat-drawer-backdrop" onClick={(e) => e.target === e.currentTarget && close()}>
      <aside
        className="chat-drawer"
        role="dialog"
        aria-modal="true"
        aria-label={tr.workspace.aiChat(projectName)}
      >
        <header className="chat-drawer-head">
          <div className="row">
            <IconSparkles size={17} className="ok" />
            <div className="grow">
              <h2>{tr.workspace.projectChat}</h2>
              <div className="row small muted">
                <span className="ellipsis">{projectName}</span>
                {branch && (
                  <span className="chip mono">
                    <IconGitBranch size={11} />
                    {branch}
                  </span>
                )}
              </div>
            </div>
            <button
              type="button"
              className="ghost small"
              disabled={messages.length === 0 || sending}
              title={tr.workspace.clearThisProjectsConversation}
              onClick={clearHistory}
            >
              <IconTrash size={13} />
              {tr.workspace.clearConversation}
            </button>
            <button type="button" className="ghost" aria-label={tr.workspace.closeChat} onClick={close}>
              <IconX size={15} />
            </button>
          </div>

          <div className="chat-context-pills" role="group" aria-label={tr.workspace.contextSentToAi}>
            <button
              type="button"
              className={"chip" + (includeGit ? " active" : "")}
              aria-pressed={includeGit}
              onClick={() => setIncludeGit((v) => !v)}
            >
              <IconGitBranch size={12} />
              Git &amp; Diff
            </button>
            <button
              type="button"
              className={"chip" + (includeLogs ? " active" : "")}
              aria-pressed={includeLogs}
              onClick={() => setIncludeLogs((v) => !v)}
            >
              <IconLogs size={12} />
              {tr.workspace.recentLogs}
            </button>
            <button
              type="button"
              className={"chip" + (includeCompose ? " active" : "")}
              aria-pressed={includeCompose}
              onClick={() => setIncludeCompose((v) => !v)}
            >
              <IconLayers size={12} />
              Compose
            </button>
          </div>
        </header>

        <div className="chat-messages">
          {messages.length === 0 ? (
            <div className="empty">
              <IconSparkles size={24} className="ok" />
              <strong>{tr.workspace.chatWithAiAbout(projectName)}</strong>
              <p className="small muted">
                {tr.workspace.blocksSelectedAboveAreSentAlong([includeGit && "Git & Diff", includeLogs && "Logs", includeCompose && "Compose"].filter(Boolean).join(", ") || tr.workspace.noExtraContext)}
              </p>
              <div className="row wrap center">
                {quickSuggestions().map((suggestion) => (
                  <button
                    key={suggestion}
                    type="button"
                    className="chip"
                    disabled={sending}
                    onClick={() => void sendMessage(suggestion)}
                  >
                    <IconSparkles size={12} className="ok" />
                    {suggestion}
                  </button>
                ))}
              </div>
            </div>
          ) : (
            messages.map((msg, idx) => {
              const isUser = msg.role === "user";
              return (
                <div
                  key={`${msg.role}-${idx}`}
                  className={`chat-bubble ${isUser ? "chat-bubble-user" : "chat-bubble-ai"}`}
                >
                  <div className="row small muted">
                    <span className={isUser ? "" : "ok"}>{isUser ? tr.common.you : tr.workspace.sheepdeskAi}</span>
                    <span className="grow" />
                    {!isUser && (
                      <button
                        type="button"
                        className="ghost small"
                        aria-label={tr.common.copyResponse}
                        onClick={() => void copyReply(idx, msg.content)}
                      >
                        {copiedIndex === idx ? <IconCheck size={12} className="ok" /> : <IconCopy size={12} />}
                        {copiedIndex === idx ? tr.common.copied2 : tr.common.copy}
                      </button>
                    )}
                  </div>
                  {isUser ? (
                    <div className="wrap" style={{ whiteSpace: "pre-wrap" }}>
                      {msg.content}
                    </div>
                  ) : (
                    <Markdown text={msg.content} />
                  )}
                </div>
              );
            })
          )}

          {sending && (
            <div className="chat-bubble chat-bubble-ai">
              <div className="row small ok">
                <IconSparkles size={13} />
                <span>{tr.workspace.analyzingTheProjectContext}</span>
              </div>
            </div>
          )}

          <div ref={endRef} />
        </div>

        {error && (
          <div className="banner danger" role="alert">
            <IconAlert size={16} />
            <pre className="grow">{error}</pre>
            <button
              type="button"
              onClick={() => {
                close();
                openSettings();
              }}
            >
              {tr.common.setUpAi}
            </button>
          </div>
        )}

        <form
          className="chat-input-bar"
          onSubmit={(e) => {
            e.preventDefault();
            void sendMessage();
          }}
        >
          <textarea
            ref={inputRef}
            rows={2}
            value={input}
            disabled={sending}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={handleKeyDown}
            placeholder={tr.workspace.askAboutDiffsLogsOrCompose}
          />
          <button type="submit" className="primary" disabled={sending || !input.trim()}>
            <IconZap size={14} />
            {sending ? tr.common.uploading : tr.common.send}
          </button>
        </form>
      </aside>
    </div>
  );
}
