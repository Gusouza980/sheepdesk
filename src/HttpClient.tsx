// Mini cliente HTTP 2.0 por projeto: requisições salvas, variáveis de ambiente, importação cURL/OpenAPI, captura de tokens e webhook catcher.
import { invoke } from "@tauri-apps/api/core";
import { type KeyboardEvent as ReactKeyboardEvent, useCallback, useEffect, useMemo, useState } from "react";
import {
  IconAlert,
  IconCheck,
  IconClock,
  IconCode,
  IconCopy,
  IconDownload,
  IconEdit,
  IconEnv,
  IconEye,
  IconEyeOff,
  IconGlobe,
  IconLock,
  IconPlay,
  IconPlug,
  IconPlus,
  IconRefresh,
  IconSearch,
  IconTrash,
  IconX,
  IconZap,
} from "./Icons";
import WebhookCatcher from "./WebhookCatcher";
import { decimal, language, locale, tr } from "./i18n";

export type HeaderPair = { key: string; value: string };

export type SavedRequest = {
  id: number;
  name: string;
  method: string;
  url: string;
  headers: HeaderPair[];
  body: string;
  updated_at: number;
};

export type HttpResponse = {
  status: number;
  status_text: string;
  headers: HeaderPair[];
  body: string;
  elapsed_ms: number;
  size_bytes: number;
  truncated: boolean;
};

export type SuggestedPort = {
  port: number;
  label?: string;
  path?: string;
};

export type HttpVar = {
  id: number;
  env: string;
  key: string;
  value: string;
  secret: boolean;
};

export type ParsedRequest = {
  name: string;
  method: string;
  url: string;
  headers: HeaderPair[];
  body: string;
};

type Props = {
  projectId: number;
  suggestedPorts: SuggestedPort[];
  onOpenTunnel?: (port: number) => void;
};

const HTTP_METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"] as const;
const PRESET_ENVS = ["dev", "staging", "prod"] as const;
const AUTH_TOKEN_KEYS = ["access_token", "token", "refresh_token", "id_token", "jwt"] as const;

type HttpMethod = (typeof HTTP_METHODS)[number];
type SubTab = "requests" | "webhooks";
type RequestTab = "headers" | "body";
type ResponseTab = "body" | "headers";
type OpenApiSourceMode = "url" | "json";

type PortShortcut = {
  key: string;
  port: number;
  label: string;
  url: string;
  displayPath: string;
};

type TokenCandidate = {
  path: string;
  targetVar: string;
  value: string;
};

function normalizeMethod(raw: string): HttpMethod {
  const upper = raw.trim().toUpperCase();
  if ((HTTP_METHODS as readonly string[]).includes(upper)) {
    return upper as HttpMethod;
  }
  return "GET";
}

function methodClass(method: string): string {
  return `http-method-${normalizeMethod(method).toLowerCase()}`;
}

function normalizeUrl(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return "";
  if (trimmed.startsWith("{{") || /^https?:\/\//i.test(trimmed) || trimmed.includes("://")) {
    return trimmed;
  }
  return `http://${trimmed}`;
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${decimal(bytes / 1024, 1)} KB`;
  return `${decimal(bytes / (1024 * 1024), 2)} MB`;
}

function formatUpdatedAt(timestamp: number): string {
  if (!Number.isFinite(timestamp) || timestamp <= 0) return "";
  const ms = timestamp < 1_000_000_000_000 ? timestamp * 1000 : timestamp;
  return new Date(ms).toLocaleDateString(locale(), {
    day: "2-digit",
    month: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function statusPillClass(status: number): string {
  if (status >= 200 && status < 300) return "pill ok-pill http-status-2xx";
  if (status >= 300 && status < 400) return "pill http-status-3xx";
  if (status >= 400 && status < 500) return "pill badge-warn http-status-4xx";
  return "pill err-pill http-status-5xx";
}

function buildPortShortcuts(ports: SuggestedPort[]): PortShortcut[] {
  const seen = new Set<string>();
  const out: PortShortcut[] = [];
  for (const item of ports) {
    if (!Number.isFinite(item.port) || item.port <= 0) continue;
    const rawPath = item.path?.trim() ?? "";
    const normalizedPath = rawPath ? (rawPath.startsWith("/") ? rawPath : `/${rawPath}`) : "/api";
    const dedupeKey = `${item.port}:${normalizedPath}`;
    if (seen.has(dedupeKey)) continue;
    seen.add(dedupeKey);
    out.push({
      key: dedupeKey,
      port: item.port,
      label: item.label?.trim() || tr.common.port(item.port),
      url: `http://localhost:${item.port}${normalizedPath}`,
      displayPath: `:${item.port}${normalizedPath}`,
    });
  }
  return out;
}

function tryPrettyJson(raw: string): { isJson: boolean; formatted: string; parsed: unknown } {
  const trimmed = raw.trim();
  if (!trimmed) return { isJson: false, formatted: raw, parsed: null };
  try {
    const parsed: unknown = JSON.parse(trimmed);
    return { isJson: true, formatted: JSON.stringify(parsed, null, 2), parsed };
  } catch {
    return { isJson: false, formatted: raw, parsed: null };
  }
}

function deriveRequestName(method: string, rawUrl: string): string {
  const normalized = normalizeUrl(rawUrl);
  if (!normalized) return tr.http.request(method);
  try {
    const parsed = new URL(normalized);
    const pathPart = parsed.pathname && parsed.pathname !== "/" ? parsed.pathname : `:${parsed.port || "80"}`;
    return `${method} ${pathPart}`;
  } catch {
    return `${method} ${normalized.slice(0, 36)}`;
  }
}

function interpolateTemplate(
  template: string,
  varMap: Map<string, HttpVar>,
  maskSecrets = false,
): { resolved: string; missing: string[]; hasTemplates: boolean } {
  const missing: string[] = [];
  const missingSet = new Set<string>();
  let hasTemplates = false;

  const resolved = template.replace(/\{\{\s*([^{}]+?)\s*\}\}/g, (match, rawKey: string) => {
    hasTemplates = true;
    const key = rawKey.trim();
    const found = varMap.get(key);
    if (found) {
      return maskSecrets && found.secret ? "••••••" : found.value;
    }
    if (!missingSet.has(key)) {
      missingSet.add(key);
      missing.push(key);
    }
    return match;
  });

  return { resolved, missing, hasTemplates };
}

function cleanVarKey(raw: string): string {
  return raw.trim().replace(/^\{\{\s*/, "").replace(/\s*\}\}$/, "").trim();
}

function extractJsonPath(root: unknown, rawPath: string): { found: boolean; value: string } {
  const trimmed = rawPath.trim();
  if (!trimmed || root === null || root === undefined) {
    return { found: false, value: "" };
  }
  const normalized = trimmed.replace(/^\$\.?/, "");
  if (!normalized) {
    if (typeof root === "string") return { found: true, value: root };
    if (typeof root === "number" || typeof root === "boolean") return { found: true, value: String(root) };
    return { found: true, value: JSON.stringify(root) };
  }

  const segments: string[] = [];
  const regex = /[^.[\]]+|\[(?:(\d+)|['"]([^'"]+)['"])\]/g;
  let match: RegExpExecArray | null;
  while ((match = regex.exec(normalized)) !== null) {
    segments.push(match[1] ?? match[2] ?? match[0]);
  }
  if (segments.length === 0) {
    return { found: false, value: "" };
  }

  let current: unknown = root;
  for (const seg of segments) {
    if (current === null || current === undefined) {
      return { found: false, value: "" };
    }
    if (Array.isArray(current)) {
      if (!/^\d+$/.test(seg)) return { found: false, value: "" };
      const idx = Number(seg);
      if (idx < 0 || idx >= current.length) return { found: false, value: "" };
      current = current[idx];
    } else if (typeof current === "object") {
      const obj = current as Record<string, unknown>;
      if (!Object.prototype.hasOwnProperty.call(obj, seg)) {
        return { found: false, value: "" };
      }
      current = obj[seg];
    } else {
      return { found: false, value: "" };
    }
  }

  if (current === undefined) return { found: false, value: "" };
  if (current === null) return { found: true, value: "null" };
  if (typeof current === "string") return { found: true, value: current };
  if (typeof current === "number" || typeof current === "boolean") return { found: true, value: String(current) };
  return { found: true, value: JSON.stringify(current) };
}

function detectTokenCandidates(root: unknown): TokenCandidate[] {
  if (!root || typeof root !== "object") return [];
  const results: TokenCandidate[] = [];
  const usedTargetVars = new Set<string>();
  const seenPaths = new Set<string>();

  const walk = (node: unknown, prefix: string, depth: number) => {
    if (depth > 3 || !node || typeof node !== "object" || Array.isArray(node)) return;
    const record = node as Record<string, unknown>;

    for (const [key, val] of Object.entries(record)) {
      const lowerKey = key.toLowerCase();
      const path = `${prefix}.${key}`;
      if (
        (AUTH_TOKEN_KEYS as readonly string[]).includes(lowerKey) &&
        (typeof val === "string" || typeof val === "number") &&
        String(val).trim().length > 0 &&
        !seenPaths.has(path)
      ) {
        seenPaths.add(path);
        const preferred = lowerKey === "access_token" && !usedTargetVars.has("token") ? "token" : lowerKey;
        usedTargetVars.add(preferred);
        results.push({
          path,
          targetVar: preferred,
          value: String(val),
        });
      }
    }

    for (const [key, val] of Object.entries(record)) {
      if (val && typeof val === "object" && !Array.isArray(val)) {
        const lowerKey = key.toLowerCase();
        if (depth === 0 || lowerKey === "data" || lowerKey === "auth" || lowerKey === "tokens" || lowerKey === "result") {
          walk(val, `${prefix}.${key}`, depth + 1);
        }
      }
    }
  };

  walk(root, "$", 0);
  return results.slice(0, 5);
}

export default function HttpClient({ projectId, suggestedPorts, onOpenTunnel }: Props) {
  const [subTab, setSubTab] = useState<SubTab>("requests");

  const [savedRequests, setSavedRequests] = useState<SavedRequest[]>([]);
  const [loadingList, setLoadingList] = useState(true);
  const [listError, setListError] = useState<string | null>(null);

  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [name, setName] = useState("");
  const [method, setMethod] = useState<HttpMethod>("GET");
  const [url, setUrl] = useState("http://localhost:8080/api");
  const [headers, setHeaders] = useState<HeaderPair[]>([]);
  const [body, setBody] = useState("");
  const [requestTab, setRequestTab] = useState<RequestTab>("headers");

  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [saveSuccess, setSaveSuccess] = useState<string | null>(null);

  const [sending, setSending] = useState(false);
  const [sendError, setSendError] = useState<string | null>(null);
  const [bodyFormatError, setBodyFormatError] = useState<string | null>(null);

  const [response, setResponse] = useState<HttpResponse | null>(null);
  const [responseTab, setResponseTab] = useState<ResponseTab>("body");
  const [prettyResponse, setPrettyResponse] = useState(true);
  const [copiedResponse, setCopiedResponse] = useState(false);

  const [confirmDelete, setConfirmDelete] = useState<SavedRequest | null>(null);
  const [deleting, setDeleting] = useState(false);

  // Variáveis de ambiente
  const [vars, setVars] = useState<HttpVar[]>([]);
  const [loadingVars, setLoadingVars] = useState(false);
  const [activeEnv, setActiveEnv] = useState("dev");
  const [customEnvs, setCustomEnvs] = useState<string[]>([]);
  const [addingEnvInline, setAddingEnvInline] = useState(false);
  const [newEnvInput, setNewEnvInput] = useState("");

  // Modal de variáveis
  const [varsModalOpen, setVarsModalOpen] = useState(false);
  const [modalEnv, setModalEnv] = useState("dev");
  const [editingVarId, setEditingVarId] = useState<number | null>(null);
  const [varKeyInput, setVarKeyInput] = useState("");
  const [varValueInput, setVarValueInput] = useState("");
  const [varSecretInput, setVarSecretInput] = useState(false);
  const [savingVar, setSavingVar] = useState(false);
  const [varsError, setVarsError] = useState<string | null>(null);
  const [revealedVarIds, setRevealedVarIds] = useState<number[]>([]);

  // Captura rápida de token
  const [capturePath, setCapturePath] = useState("$.access_token");
  const [captureVarKey, setCaptureVarKey] = useState("token");
  const [captureSecret, setCaptureSecret] = useState(true);
  const [capturing, setCapturing] = useState(false);
  const [captureFeedback, setCaptureFeedback] = useState<string | null>(null);
  const [captureError, setCaptureError] = useState<string | null>(null);

  // Importar cURL
  const [curlModalOpen, setCurlModalOpen] = useState(false);
  const [curlRaw, setCurlRaw] = useState("");
  const [parsingCurl, setParsingCurl] = useState(false);
  const [curlError, setCurlError] = useState<string | null>(null);

  // Importar OpenAPI / Swagger
  const [openApiModalOpen, setOpenApiModalOpen] = useState(false);
  const [openApiMode, setOpenApiMode] = useState<OpenApiSourceMode>("url");
  const [openApiUrl, setOpenApiUrl] = useState("");
  const [openApiJson, setOpenApiJson] = useState("");
  const [parsingOpenApi, setParsingOpenApi] = useState(false);
  const [openApiError, setOpenApiError] = useState<string | null>(null);
  const [openApiEndpoints, setOpenApiEndpoints] = useState<ParsedRequest[]>([]);
  const [openApiSearch, setOpenApiSearch] = useState("");
  const [selectedEndpointIndices, setSelectedEndpointIndices] = useState<number[]>([]);
  const [importingOpenApi, setImportingOpenApi] = useState(false);

  const portShortcuts = useMemo(() => buildPortShortcuts(suggestedPorts), [suggestedPorts, language()]);

  const activeHeaders = useMemo(
    () =>
      headers
        .filter((pair) => pair.key.trim().length > 0)
        .map((pair) => ({ key: pair.key.trim(), value: pair.value })),
    [headers],
  );

  const availableEnvs = useMemo(() => {
    const set = new Set<string>(PRESET_ENVS);
    for (const envName of customEnvs) {
      if (envName.trim()) set.add(envName.trim());
    }
    for (const v of vars) {
      if (v.env.trim()) set.add(v.env.trim());
    }
    const extras = Array.from(set)
      .filter((e) => !(PRESET_ENVS as readonly string[]).includes(e))
      .sort((a, b) => a.localeCompare(b));
    return [...PRESET_ENVS, ...extras];
  }, [vars, customEnvs]);

  const activeEnvVars = useMemo(
    () => vars.filter((v) => v.env === activeEnv),
    [vars, activeEnv],
  );

  const activeVarMap = useMemo(() => {
    const map = new Map<string, HttpVar>();
    for (const v of activeEnvVars) {
      map.set(v.key, v);
    }
    return map;
  }, [activeEnvVars]);

  const modalEnvVars = useMemo(
    () => vars.filter((v) => v.env === modalEnv),
    [vars, modalEnv],
  );

  const interpolatedPreview = useMemo(() => {
    const urlMasked = interpolateTemplate(url, activeVarMap, true);
    const urlFull = interpolateTemplate(url, activeVarMap, false);
    const missingSet = new Set<string>(urlFull.missing);
    const headerResults = activeHeaders.map((h) => {
      const val = interpolateTemplate(h.value, activeVarMap, false);
      val.missing.forEach((m) => missingSet.add(m));
      return { key: h.key, value: val.resolved };
    });
    const bodyResult = interpolateTemplate(body, activeVarMap, false);
    bodyResult.missing.forEach((m) => missingSet.add(m));

    return {
      urlHasTemplates: urlFull.hasTemplates,
      urlMaskedPreview: normalizeUrl(urlMasked.resolved),
      urlResolved: normalizeUrl(urlFull.resolved),
      urlMissing: urlFull.missing,
      headersResolved: headerResults,
      bodyResolved: bodyResult.resolved,
      allMissing: Array.from(missingSet),
    };
  }, [url, activeHeaders, body, activeVarMap]);

  const parsedResponseBody = useMemo(
    () => (response ? tryPrettyJson(response.body) : { isJson: false, formatted: "", parsed: null }),
    [response],
  );

  const displayedResponseBody = useMemo(() => {
    if (!response) return "";
    if (prettyResponse && parsedResponseBody.isJson) {
      return parsedResponseBody.formatted;
    }
    return response.body;
  }, [response, prettyResponse, parsedResponseBody]);

  const tokenCandidates = useMemo(
    () => (parsedResponseBody.isJson ? detectTokenCandidates(parsedResponseBody.parsed) : []),
    [parsedResponseBody],
  );

  const manualCaptureResult = useMemo(
    () =>
      parsedResponseBody.isJson
        ? extractJsonPath(parsedResponseBody.parsed, capturePath)
        : { found: false, value: "" },
    [parsedResponseBody, capturePath],
  );

  const filteredOpenApiEndpoints = useMemo(() => {
    const q = openApiSearch.trim().toLowerCase();
    return openApiEndpoints
      .map((item, idx) => ({ item, idx }))
      .filter(({ item }) => {
        if (!q) return true;
        return (
          item.name.toLowerCase().includes(q) ||
          item.url.toLowerCase().includes(q) ||
          item.method.toLowerCase().includes(q)
        );
      });
  }, [openApiEndpoints, openApiSearch]);

  const loadSavedRequests = useCallback(async () => {
    setLoadingList(true);
    setListError(null);
    try {
      const list = await invoke<SavedRequest[]>("http_list", { projectId });
      setSavedRequests(list);
    } catch (err) {
      setListError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoadingList(false);
    }
  }, [projectId]);

  const loadVars = useCallback(async () => {
    setLoadingVars(true);
    try {
      const list = await invoke<HttpVar[]>("http_list_vars", { projectId });
      setVars(list);
    } catch (err) {
      setVarsError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoadingVars(false);
    }
  }, [projectId]);

  useEffect(() => {
    setSelectedId(null);
    setName("");
    setMethod("GET");
    setUrl(portShortcuts[0]?.url ?? "http://localhost:8080/api");
    setHeaders([]);
    setBody("");
    setResponse(null);
    setSendError(null);
    setSaveError(null);
    setSaveSuccess(null);
    setBodyFormatError(null);
    setActiveEnv("dev");
    setCustomEnvs([]);
    setVarsModalOpen(false);
    setCurlModalOpen(false);
    setOpenApiModalOpen(false);
    setCaptureFeedback(null);
    setCaptureError(null);
    void loadSavedRequests();
    void loadVars();
  }, [projectId, loadSavedRequests, loadVars]);

  useEffect(() => {
    if (tokenCandidates.length > 0) {
      setCapturePath(tokenCandidates[0].path);
      setCaptureVarKey(tokenCandidates[0].targetVar);
      setCaptureSecret(true);
    }
    setCaptureFeedback(null);
    setCaptureError(null);
  }, [response, tokenCandidates]);

  useEffect(() => {
    if (!confirmDelete && !varsModalOpen && !curlModalOpen && !openApiModalOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (confirmDelete && !deleting) {
        setConfirmDelete(null);
        return;
      }
      if (varsModalOpen && !savingVar) {
        setVarsModalOpen(false);
        return;
      }
      if (curlModalOpen && !parsingCurl) {
        setCurlModalOpen(false);
        return;
      }
      if (openApiModalOpen && !importingOpenApi) {
        setOpenApiModalOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    confirmDelete,
    deleting,
    varsModalOpen,
    savingVar,
    curlModalOpen,
    parsingCurl,
    openApiModalOpen,
    importingOpenApi,
  ]);

  useEffect(() => {
    if (!saveSuccess) return;
    const timer = window.setTimeout(() => setSaveSuccess(null), 2600);
    return () => window.clearTimeout(timer);
  }, [saveSuccess]);

  useEffect(() => {
    if (!copiedResponse) return;
    const timer = window.setTimeout(() => setCopiedResponse(false), 2000);
    return () => window.clearTimeout(timer);
  }, [copiedResponse]);

  useEffect(() => {
    if (!captureFeedback) return;
    const timer = window.setTimeout(() => setCaptureFeedback(null), 2600);
    return () => window.clearTimeout(timer);
  }, [captureFeedback]);

  const handleNewRequest = () => {
    setSelectedId(null);
    setName("");
    setMethod("GET");
    setUrl(portShortcuts[0]?.url ?? "http://localhost:8080/api");
    setHeaders([]);
    setBody("");
    setResponse(null);
    setSendError(null);
    setSaveError(null);
    setSaveSuccess(null);
    setBodyFormatError(null);
  };

  const handleSelectSaved = (req: SavedRequest) => {
    setSelectedId(req.id);
    setName(req.name);
    setMethod(normalizeMethod(req.method));
    setUrl(req.url);
    setHeaders(req.headers.map((h) => ({ key: h.key, value: h.value })));
    setBody(req.body);
    setSendError(null);
    setSaveError(null);
    setSaveSuccess(null);
    setBodyFormatError(null);
  };

  const applyParsedRequest = (parsed: ParsedRequest, feedbackMessage: string) => {
    setSelectedId(null);
    setName(parsed.name?.trim() || deriveRequestName(normalizeMethod(parsed.method), parsed.url));
    setMethod(normalizeMethod(parsed.method));
    setUrl(parsed.url);
    setHeaders((parsed.headers ?? []).map((h) => ({ key: h.key, value: h.value })));
    setBody(parsed.body ?? "");
    if ((parsed.body ?? "").trim().length > 0 && (parsed.headers ?? []).length === 0) {
      setRequestTab("body");
    }
    setResponse(null);
    setSendError(null);
    setSaveError(null);
    setBodyFormatError(null);
    setSaveSuccess(feedbackMessage);
  };

  const handleSend = async () => {
    const normalizedRaw = normalizeUrl(url);
    if (!normalizedRaw) {
      setSendError(tr.http.enterValidUrlBeforeSendingRequest);
      return;
    }
    if (normalizedRaw !== url) {
      setUrl(normalizedRaw);
    }

    if (interpolatedPreview.urlMissing.length > 0) {
      setSendError(
        tr.http.variablesInUrlAreNotDefined(activeEnv, interpolatedPreview.urlMissing
          .map((k) => `{{${k}}}`)
          .join(", ")),
      );
      return;
    }

    const targetUrl = interpolatedPreview.urlResolved;
    if (!targetUrl) {
      setSendError(tr.http.resolvedUrlIsEmpty);
      return;
    }

    setSending(true);
    setSendError(null);
    try {
      const res = await invoke<HttpResponse>("http_send", {
        method,
        url: targetUrl,
        headers: interpolatedPreview.headersResolved,
        body: interpolatedPreview.bodyResolved,
      });
      setResponse(res);
      setResponseTab("body");
      setPrettyResponse(true);
    } catch (err) {
      setSendError(err instanceof Error ? err.message : String(err));
    } finally {
      setSending(false);
    }
  };

  const handleSave = async (asNew = false) => {
    const normalized = normalizeUrl(url);
    if (!normalized) {
      setSaveError(tr.http.enterRequestUrlBeforeSaving);
      return;
    }
    const finalName = name.trim() || deriveRequestName(method, normalized);
    setSaving(true);
    setSaveError(null);
    setSaveSuccess(null);
    try {
      const targetId = asNew ? null : selectedId;
      const updatedList = await invoke<SavedRequest[]>("http_save", {
        id: targetId,
        projectId,
        name: finalName,
        method,
        url: normalized,
        headers: activeHeaders,
        body,
      });
      setSavedRequests(updatedList);
      setName(finalName);
      setUrl(normalized);
      if (targetId === null) {
        const matched =
          updatedList.find((item) => item.name === finalName && item.url === normalized && item.method === method) ??
          updatedList[0] ??
          null;
        if (matched) setSelectedId(matched.id);
      }
      setSaveSuccess(targetId === null ? tr.http.requestSaved : tr.http.requestUpdated);
    } catch (err) {
      setSaveError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  const handleDeleteConfirmed = async () => {
    if (!confirmDelete || deleting) return;
    const target = confirmDelete;
    setDeleting(true);
    setListError(null);
    try {
      await invoke<void>("http_delete", { id: target.id });
      setSavedRequests((prev) => prev.filter((item) => item.id !== target.id));
      if (selectedId === target.id) {
        setSelectedId(null);
      }
      setConfirmDelete(null);
    } catch (err) {
      setListError(err instanceof Error ? err.message : String(err));
      setConfirmDelete(null);
    } finally {
      setDeleting(false);
    }
  };

  const handleShortcutClick = (shortcut: PortShortcut) => {
    setUrl(shortcut.url);
    setSendError(null);
  };

  const handleAddHeader = (preset?: HeaderPair) => {
    setHeaders((prev) => [...prev, preset ? { ...preset } : { key: "", value: "" }]);
  };

  const handleUpdateHeader = (index: number, field: "key" | "value", value: string) => {
    setHeaders((prev) => prev.map((item, idx) => (idx === index ? { ...item, [field]: value } : item)));
  };

  const handleRemoveHeader = (index: number) => {
    setHeaders((prev) => prev.filter((_, idx) => idx !== index));
  };

  const handleFormatJson = () => {
    setBodyFormatError(null);
    if (!body.trim()) return;
    try {
      const parsed: unknown = JSON.parse(body);
      setBody(JSON.stringify(parsed, null, 2));
    } catch (err) {
      setBodyFormatError(tr.http.invalidJson(err instanceof Error ? err.message : String(err)));
    }
  };

  const handleCopyResponse = async () => {
    if (!response) return;
    const contentToCopy =
      responseTab === "headers"
        ? response.headers.map((h) => `${h.key}: ${h.value}`).join("\n")
        : displayedResponseBody;
    try {
      await navigator.clipboard.writeText(contentToCopy);
      setCopiedResponse(true);
    } catch (err) {
      setSendError(tr.http.couldNotCopy(err instanceof Error ? err.message : String(err)));
    }
  };

  const handleShortcutKeyDown = (e: ReactKeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) => {
    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
      e.preventDefault();
      if (!sending) {
        void handleSend();
      }
    }
  };

  // Gerenciamento de ambientes & variáveis
  const handleCreateCustomEnv = () => {
    const cleaned = newEnvInput.trim();
    if (!cleaned) return;
    setCustomEnvs((prev) => (prev.includes(cleaned) ? prev : [...prev, cleaned]));
    setActiveEnv(cleaned);
    setModalEnv(cleaned);
    setNewEnvInput("");
    setAddingEnvInline(false);
  };

  const openVarsModal = () => {
    setModalEnv(activeEnv);
    setEditingVarId(null);
    setVarKeyInput("");
    setVarValueInput("");
    setVarSecretInput(false);
    setVarsError(null);
    setVarsModalOpen(true);
  };

  const handleStartEditVar = (item: HttpVar) => {
    setModalEnv(item.env);
    setEditingVarId(item.id);
    setVarKeyInput(item.key);
    setVarValueInput(item.value);
    setVarSecretInput(item.secret);
    setVarsError(null);
  };

  const handleResetVarForm = () => {
    setEditingVarId(null);
    setVarKeyInput("");
    setVarValueInput("");
    setVarSecretInput(false);
    setVarsError(null);
  };

  const handleSaveVar = async () => {
    const key = cleanVarKey(varKeyInput);
    const env = modalEnv.trim();
    if (!env) {
      setVarsError(tr.http.enterTheEnvironmentName);
      return;
    }
    if (!key) {
      setVarsError(tr.http.enterVariableNameEGBase);
      return;
    }
    if (/\s/.test(key)) {
      setVarsError(tr.http.variableNameCannotContainSpaces);
      return;
    }

    const previousVar = editingVarId != null ? vars.find((v) => v.id === editingVarId) : null;

    setSavingVar(true);
    setVarsError(null);
    try {
      if (previousVar && (previousVar.env !== env || previousVar.key !== key)) {
        await invoke<void>("http_delete_var", { id: previousVar.id });
      }
      await invoke("http_save_var", {
        projectId,
        env,
        key,
        value: varValueInput,
        secret: varSecretInput,
      });
      await loadVars();
      setActiveEnv(env);
      handleResetVarForm();
    } catch (err) {
      setVarsError(err instanceof Error ? err.message : String(err));
    } finally {
      setSavingVar(false);
    }
  };

  const handleDeleteVar = async (id: number) => {
    setVarsError(null);
    try {
      await invoke<void>("http_delete_var", { id });
      if (editingVarId === id) {
        handleResetVarForm();
      }
      await loadVars();
    } catch (err) {
      setVarsError(err instanceof Error ? err.message : String(err));
    }
  };

  const toggleRevealVar = (id: number) => {
    setRevealedVarIds((prev) => (prev.includes(id) ? prev.filter((item) => item !== id) : [...prev, id]));
  };

  // Captura de token
  const saveCapturedToken = async (targetKeyRaw: string, value: string, secret: boolean) => {
    const key = cleanVarKey(targetKeyRaw);
    if (!key) {
      setCaptureError(tr.http.enterTargetVariableName);
      return;
    }
    setCapturing(true);
    setCaptureError(null);
    setCaptureFeedback(null);
    try {
      await invoke("http_save_var", {
        projectId,
        env: activeEnv,
        key,
        value,
        secret,
      });
      await loadVars();
      setCaptureFeedback(tr.http.savedIn(key, activeEnv));
    } catch (err) {
      setCaptureError(err instanceof Error ? err.message : String(err));
    } finally {
      setCapturing(false);
    }
  };

  const handleQuickCandidateCapture = (candidate: TokenCandidate) => {
    setCapturePath(candidate.path);
    setCaptureVarKey(candidate.targetVar);
    setCaptureSecret(true);
    void saveCapturedToken(candidate.targetVar, candidate.value, true);
  };

  const handleManualCapture = () => {
    if (!manualCaptureResult.found) {
      setCaptureError(tr.http.pathNotFoundInJsonResponse(capturePath));
      return;
    }
    void saveCapturedToken(captureVarKey, manualCaptureResult.value, captureSecret);
  };

  // Importar cURL
  const handleParseCurl = async () => {
    const raw = curlRaw.trim();
    if (!raw) {
      setCurlError(tr.http.pasteCurlCommandBeforeImporting);
      return;
    }
    setParsingCurl(true);
    setCurlError(null);
    try {
      const parsed = await invoke<ParsedRequest>("http_parse_curl", { raw });
      applyParsedRequest(parsed, tr.http.curlCommandLoadedIntoEditor);
      setCurlModalOpen(false);
      setCurlRaw("");
    } catch (err) {
      setCurlError(err instanceof Error ? err.message : String(err));
    } finally {
      setParsingCurl(false);
    }
  };

  // Importar OpenAPI
  const openOpenApiModal = () => {
    setOpenApiError(null);
    setOpenApiEndpoints([]);
    setOpenApiSearch("");
    setSelectedEndpointIndices([]);
    setOpenApiUrl(portShortcuts[0] ? `http://localhost:${portShortcuts[0].port}/openapi.json` : "");
    setOpenApiJson("");
    setOpenApiModalOpen(true);
  };

  const handleParseOpenApi = async () => {
    const source = openApiMode === "url" ? openApiUrl.trim() : openApiJson.trim();
    if (!source) {
      setOpenApiError(
        openApiMode === "url"
          ? tr.http.enterLocalUrlOfOpenapiSwagger
          : tr.http.pasteJsonContentOfOpenapiSwagger,
      );
      return;
    }
    setParsingOpenApi(true);
    setOpenApiError(null);
    try {
      const parsedList = await invoke<ParsedRequest[]>("http_import_openapi", { source });
      setOpenApiEndpoints(parsedList);
      setSelectedEndpointIndices(parsedList.map((_, idx) => idx));
      if (parsedList.length === 0) {
        setOpenApiError(tr.http.noEndpointsWereFoundInGiven);
      }
    } catch (err) {
      setOpenApiError(err instanceof Error ? err.message : String(err));
    } finally {
      setParsingOpenApi(false);
    }
  };

  const toggleOpenApiSelection = (idx: number) => {
    setSelectedEndpointIndices((prev) =>
      prev.includes(idx) ? prev.filter((item) => item !== idx) : [...prev, idx],
    );
  };

  const handleSelectAllFilteredOpenApi = () => {
    const filteredIds = filteredOpenApiEndpoints.map(({ idx }) => idx);
    const allSelected = filteredIds.every((id) => selectedEndpointIndices.includes(id));
    if (allSelected) {
      setSelectedEndpointIndices((prev) => prev.filter((id) => !filteredIds.includes(id)));
    } else {
      setSelectedEndpointIndices((prev) => Array.from(new Set([...prev, ...filteredIds])));
    }
  };

  const handleLoadOpenApiEndpoint = (req: ParsedRequest) => {
    applyParsedRequest(req, tr.http.endpointLoadedIntoEditor(req.name || req.url));
    setOpenApiModalOpen(false);
  };

  const handleImportSelectedOpenApi = async () => {
    const targets = selectedEndpointIndices
      .map((idx) => openApiEndpoints[idx])
      .filter((item): item is ParsedRequest => Boolean(item));
    if (targets.length === 0) return;

    setImportingOpenApi(true);
    setOpenApiError(null);
    let importedCount = 0;
    let latestList: SavedRequest[] | null = null;

    try {
      for (const req of targets) {
        const normalized = normalizeUrl(req.url);
        const finalMethod = normalizeMethod(req.method);
        const finalName = req.name?.trim() || deriveRequestName(finalMethod, normalized);
        latestList = await invoke<SavedRequest[]>("http_save", {
          id: null,
          projectId,
          name: finalName,
          method: finalMethod,
          url: normalized,
          headers: req.headers ?? [],
          body: req.body ?? "",
        });
        importedCount += 1;
      }
      if (latestList) {
        setSavedRequests(latestList);
      } else {
        await loadSavedRequests();
      }
      setOpenApiModalOpen(false);
      setSaveSuccess(tr.http.endpointsImportedFromOpenapi(importedCount));
    } catch (err) {
      if (latestList) {
        setSavedRequests(latestList);
      }
      setOpenApiError(
        tr.http.importedOfError({ importedCount, n: targets.length, value: err instanceof Error ? err.message : String(err) }),
      );
    } finally {
      setImportingOpenApi(false);
    }
  };

  return (
    <div className="http-module">
      <div className="row http-subtabs" style={{ justifyContent: "space-between", marginBottom: 12 }}>
        <div className="tabs" role="tablist" aria-label={tr.http.httpClientModes}>
          <button
            type="button"
            role="tab"
            aria-selected={subTab === "requests"}
            className={subTab === "requests" ? "active" : ""}
            onClick={() => setSubTab("requests")}
          >
            <IconGlobe size={14} />
            {tr.http.httpRequests}
            <span className="tab-count">{savedRequests.length}</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={subTab === "webhooks"}
            className={subTab === "webhooks" ? "active" : ""}
            onClick={() => setSubTab("webhooks")}
          >
            <IconZap size={14} />
            {tr.http.webhookCatcher}
          </button>
        </div>

        {subTab === "requests" && (
          <div className="row" style={{ gap: 8 }}>
            <button
              type="button"
              onClick={() => {
                setCurlError(null);
                setCurlModalOpen(true);
              }}
              title={tr.http.importCurlCommandIntoEditor}
            >
              <IconCode size={14} />
              {tr.http.importCurl}
            </button>
            <button
              type="button"
              onClick={openOpenApiModal}
              title={tr.http.importCollectionOfOpenapiSwaggerEndpoints}
            >
              <IconDownload size={14} />
              {tr.http.importOpenapi}
            </button>
          </div>
        )}
      </div>

      {subTab === "webhooks" ? (
        <WebhookCatcher onOpenTunnel={onOpenTunnel} />
      ) : (
        <div className="http-workbench">
          <aside className="http-sidebar card" aria-label={tr.http.savedRequests}>
            <div className="row http-sidebar-head">
              <div className="row grow" style={{ gap: 6 }}>
                <IconGlobe size={15} />
                <strong>{tr.http.saved}</strong>
                <span className="section-count">{savedRequests.length}</span>
              </div>
              <button
                type="button"
                className="ghost icon-btn"
                onClick={() => void loadSavedRequests()}
                disabled={loadingList}
                title={tr.http.reloadSavedRequests}
                aria-label={tr.http.reloadSavedRequests}
              >
                <IconRefresh size={14} />
              </button>
            </div>

            <button type="button" className="start http-new-btn" onClick={handleNewRequest}>
              <IconPlus size={14} />
              {tr.http.newRequest}
            </button>

            {listError && (
              <div className="banner danger small">
                <IconAlert size={14} />
                <span className="grow">{listError}</span>
              </div>
            )}

            <div className="http-saved-list">
              {loadingList ? (
                <div className="muted small">{tr.http.loadingRequests}</div>
              ) : savedRequests.length === 0 ? (
                <div className="empty http-sidebar-empty">
                  <p className="muted small">{tr.http.noSavedRequestsInThisProject}</p>
                </div>
              ) : (
                savedRequests.map((req) => {
                  const active = selectedId === req.id;
                  return (
                    <div key={req.id} className={`http-saved-item${active ? " active" : ""}`}>
                      <button
                        type="button"
                        className="http-saved-select"
                        onClick={() => handleSelectSaved(req)}
                        title={`${req.method} ${req.url}`}
                      >
                        <div className="row" style={{ gap: 6, width: "100%" }}>
                          <span className={`http-method-badge mono ${methodClass(req.method)}`}>
                            {normalizeMethod(req.method)}
                          </span>
                          <span className="ellipsis grow http-saved-name">{req.name}</span>
                        </div>
                        <div className="mono small muted ellipsis http-saved-url">{req.url}</div>
                        {req.updated_at > 0 && (
                          <div className="small muted http-saved-date">{formatUpdatedAt(req.updated_at)}</div>
                        )}
                      </button>
                      <button
                        type="button"
                        className="ghost icon-btn http-saved-delete"
                        onClick={() => setConfirmDelete(req)}
                        title={tr.http.delete(req.name)}
                        aria-label={tr.http.deleteRequest(req.name)}
                      >
                        <IconTrash size={13} />
                      </button>
                    </div>
                  );
                })
              )}
            </div>
          </aside>

          <section className="http-main">
            <div className="card http-request-card">
              <div className="toolbar-card http-env-bar">
                <div className="row" style={{ gap: 6 }}>
                  <IconEnv size={14} />
                  <span className="small muted">{tr.http.environment}</span>
                  <select
                    className="mono"
                    value={activeEnv}
                    onChange={(e) => setActiveEnv(e.target.value)}
                    aria-label={tr.http.activeEnvironment}
                  >
                    {availableEnvs.map((envName) => (
                      <option key={envName} value={envName}>
                        {envName}
                      </option>
                    ))}
                  </select>

                  {addingEnvInline ? (
                    <div className="row" style={{ gap: 4 }}>
                      <input
                        type="text"
                        className="mono"
                        value={newEnvInput}
                        onChange={(e) => setNewEnvInput(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") {
                            e.preventDefault();
                            handleCreateCustomEnv();
                          } else if (e.key === "Escape") {
                            setAddingEnvInline(false);
                            setNewEnvInput("");
                          }
                        }}
                        placeholder={tr.http.eGLocalDocker}
                        aria-label={tr.http.newEnvironmentName}
                        style={{ width: 130 }}
                      />
                      <button type="button" className="start" onClick={handleCreateCustomEnv}>
                        {tr.http.create}
                      </button>
                      <button
                        type="button"
                        className="ghost icon-btn"
                        onClick={() => {
                          setAddingEnvInline(false);
                          setNewEnvInput("");
                        }}
                        aria-label={tr.http.cancelNewEnvironment}
                      >
                        <IconX size={13} />
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      className="ghost small"
                      onClick={() => setAddingEnvInline(true)}
                      title={tr.http.createNewEnvironment}
                    >
                      <IconPlus size={13} />
                      {tr.common.environment2}
                    </button>
                  )}
                </div>

                <div className="row grow" style={{ justifyContent: "flex-end", gap: 8 }}>
                  {activeEnvVars.length > 0 && (
                    <span className="small muted mono">
                      {activeEnvVars
                        .slice(0, 3)
                        .map((v) => `{{${v.key}}}`)
                        .join(" · ")}
                      {activeEnvVars.length > 3 ? ` +${activeEnvVars.length - 3}` : ""}
                    </span>
                  )}
                  <button type="button" onClick={openVarsModal}>
                    <IconEnv size={14} />
                    {tr.http.variables(activeEnvVars.length)}
                  </button>
                </div>
              </div>

              <div className="toolbar-card http-url-bar">
                <select
                  className={`mono http-method-select ${methodClass(method)}`}
                  data-method={method}
                  value={method}
                  onChange={(e) => setMethod(normalizeMethod(e.target.value))}
                  aria-label={tr.http.httpMethod}
                >
                  {HTTP_METHODS.map((m) => (
                    <option key={m} value={m}>
                      {m}
                    </option>
                  ))}
                </select>

                <input
                  type="text"
                  className="grow mono http-url-input"
                  value={url}
                  onChange={(e) => setUrl(e.target.value)}
                  onKeyDown={handleShortcutKeyDown}
                  placeholder={tr.http.httpLocalhost8080ApiOrUsers}
                  aria-label={tr.http.requestUrl}
                />

                <button
                  type="button"
                  className="primary http-send-btn"
                  onClick={() => void handleSend()}
                  disabled={sending || !url.trim()}
                  title={tr.http.sendRequestCtrlEnter}
                >
                  <IconPlay size={14} />
                  {sending ? tr.common.uploading : tr.common.send}
                </button>
              </div>

              {interpolatedPreview.urlHasTemplates && (
                <div className="row small muted http-url-preview" style={{ gap: 6 }}>
                  <span>{tr.http.resolvedUrl(activeEnv)}</span>
                  <code className="mono" style={{ color: "var(--text-2)" }}>
                    {interpolatedPreview.urlMaskedPreview}
                  </code>
                </div>
              )}

              {interpolatedPreview.allMissing.length > 0 && (
                <div className="banner warning small">
                  <IconAlert size={14} />
                  <span className="grow">
                    {tr.http.variablesNotDefinedInEnvironment(activeEnv)}:{" "}
                    <span className="mono">
                      {interpolatedPreview.allMissing.map((k) => `{{${k}}}`).join(", ")}
                    </span>
                  </span>
                  <button type="button" className="ghost small" onClick={openVarsModal}>
                    {tr.http.defineVariables}
                  </button>
                </div>
              )}

              <div className="row http-save-bar">
                <input
                  type="text"
                  className="grow http-name-input"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  placeholder={tr.http.requestNameEGListUsers}
                  aria-label={tr.http.requestName}
                />
                <button
                  type="button"
                  className="start"
                  onClick={() => void handleSave(false)}
                  disabled={saving || !url.trim()}
                >
                  <IconCheck size={14} />
                  {saving ? tr.common.saving : selectedId !== null ? tr.common.refresh : tr.common.save}
                </button>
                {selectedId !== null && (
                  <button
                    type="button"
                    onClick={() => void handleSave(true)}
                    disabled={saving || !url.trim()}
                    title={tr.http.saveCopyAsNewRequest}
                  >
                    <IconPlus size={14} />
                    {tr.http.saveAsNew}
                  </button>
                )}
              </div>

              {portShortcuts.length > 0 && (
                <div className="row chips http-ports-bar">
                  <span className="small muted row" style={{ gap: 4 }}>
                    <IconPlug size={13} />
                    {tr.http.localPorts}
                  </span>
                  {portShortcuts.map((shortcut) => (
                    <button
                      key={shortcut.key}
                      type="button"
                      className="chip mono http-port-chip"
                      onClick={() => handleShortcutClick(shortcut)}
                      title={tr.http.fillTheUrlWith(shortcut.url)}
                    >
                      <span>{shortcut.displayPath}</span>
                      <span className="muted">· {shortcut.label}</span>
                    </button>
                  ))}
                </div>
              )}

              {saveError && (
                <div className="banner danger small">
                  <IconAlert size={14} />
                  <span className="grow">{saveError}</span>
                  <button
                    type="button"
                    className="ghost icon-btn"
                    onClick={() => setSaveError(null)}
                    aria-label={tr.common.dismissError}
                  >
                    <IconX size={13} />
                  </button>
                </div>
              )}

              {saveSuccess && (
                <div className="banner success small">
                  <IconCheck size={14} />
                  <span>{saveSuccess}</span>
                </div>
              )}

              <div className="row" style={{ justifyContent: "space-between" }}>
                <div className="tabs" role="tablist" aria-label={tr.http.requestTabs}>
                  <button
                    type="button"
                    role="tab"
                    aria-selected={requestTab === "headers"}
                    className={requestTab === "headers" ? "active" : ""}
                    onClick={() => setRequestTab("headers")}
                  >
                    Headers
                    <span className="tab-count">{activeHeaders.length}</span>
                  </button>
                  <button
                    type="button"
                    role="tab"
                    aria-selected={requestTab === "body"}
                    className={requestTab === "body" ? "active" : ""}
                    onClick={() => setRequestTab("body")}
                  >
                    Body
                    {body.trim().length > 0 && <span className="tab-count">{formatBytes(body.length)}</span>}
                  </button>
                </div>

                <span className="small muted mono">{tr.http.ctrlEnterToSendSupports}</span>
              </div>

              {requestTab === "headers" ? (
                <div className="http-headers-editor">
                  {headers.length === 0 ? (
                    <div className="http-headers-empty muted small">
                      {tr.http.noHeadersSetAddCustomHeaders}
                    </div>
                  ) : (
                    <table className="http-headers-table">
                      <thead>
                        <tr>
                          <th>Header</th>
                          <th>{tr.http.value}</th>
                          <th style={{ width: 44 }} aria-label={tr.common.remove} />
                        </tr>
                      </thead>
                      <tbody>
                        {headers.map((pair, idx) => (
                          <tr key={idx}>
                            <td>
                              <input
                                type="text"
                                className="mono http-header-input"
                                value={pair.key}
                                onChange={(e) => handleUpdateHeader(idx, "key", e.target.value)}
                                placeholder="Content-Type"
                                aria-label={tr.http.headerName(idx + 1)}
                              />
                            </td>
                            <td>
                              <input
                                type="text"
                                className="mono http-header-input"
                                value={pair.value}
                                onChange={(e) => handleUpdateHeader(idx, "value", e.target.value)}
                                placeholder={tr.http.applicationJsonOrBearer}
                                aria-label={tr.http.headerValue(idx + 1)}
                              />
                            </td>
                            <td>
                              <button
                                type="button"
                                className="ghost icon-btn"
                                onClick={() => handleRemoveHeader(idx)}
                                title={tr.http.removeHeader}
                                aria-label={tr.http.removeHeader2(idx + 1)}
                              >
                                <IconX size={14} />
                              </button>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  )}

                  <div className="row http-headers-actions">
                    <button type="button" className="dashed" onClick={() => handleAddHeader()}>
                      <IconPlus size={14} />
                      {tr.http.addHeader}
                    </button>
                    <button
                      type="button"
                      className="chip mono"
                      onClick={() => handleAddHeader({ key: "Content-Type", value: "application/json" })}
                    >
                      + Content-Type: JSON
                    </button>
                    <button
                      type="button"
                      className="chip mono"
                      onClick={() => handleAddHeader({ key: "Authorization", value: "Bearer {{token}}" })}
                    >
                      + Authorization: Bearer {"{{token}}"}
                    </button>
                  </div>
                </div>
              ) : (
                <div className="http-body-editor">
                  <div className="row" style={{ justifyContent: "space-between" }}>
                    <span className="small muted">
                      {method === "GET" || method === "HEAD"
                        ? tr.http.requestsUsuallyDoNotSendBody(method)
                        : tr.http.requestBodyJsonTextOrRaw}
                    </span>
                    <div className="row">
                      <button
                        type="button"
                        onClick={handleFormatJson}
                        disabled={!body.trim()}
                        title={tr.http.formatContentAsIndentedJson}
                      >
                        {tr.common.formatJson}
                      </button>
                      {body.length > 0 && (
                        <button
                          type="button"
                          className="ghost"
                          onClick={() => {
                            setBody("");
                            setBodyFormatError(null);
                          }}
                        >
                          {tr.common.clear}
                        </button>
                      )}
                    </div>
                  </div>

                  {bodyFormatError && (
                    <div className="banner danger small">
                      <IconAlert size={14} />
                      <span>{bodyFormatError}</span>
                    </div>
                  )}

                  <textarea
                    className="mono http-body"
                    value={body}
                    onChange={(e) => {
                      setBody(e.target.value);
                      if (bodyFormatError) setBodyFormatError(null);
                    }}
                    onKeyDown={handleShortcutKeyDown}
                    rows={8}
                    placeholder={tr.http.exampleValue}
                    aria-label={tr.http.requestBody}
                  />
                </div>
              )}
            </div>

            <div className="card http-response">
              {sending && (
                <div className="banner working">
                  <span>{tr.http.sendingTo(method, interpolatedPreview.urlMaskedPreview || normalizeUrl(url))}</span>
                  <div className="progress" />
                </div>
              )}

              {sendError && (
                <div className="banner danger">
                  <IconAlert size={16} />
                  <span className="grow">{sendError}</span>
                  <button
                    type="button"
                    className="ghost icon-btn"
                    onClick={() => setSendError(null)}
                    aria-label={tr.http.dismissErrorMessage}
                  >
                    <IconX size={14} />
                  </button>
                </div>
              )}

              {!response && !sending && !sendError && (
                <div className="empty">
                  <IconGlobe size={24} />
                  <p className="muted">
                    {tr.http.chooseMethodEnterUrlOrClick}{" "}
                    <strong className="mono">{tr.common.send}</strong> (<span className="mono">Ctrl+Enter</span>).
                  </p>
                </div>
              )}

              {response && (
                <>
                  <div className="row http-response-meta" style={{ justifyContent: "space-between" }}>
                    <div className="row">
                      <span className={statusPillClass(response.status)}>
                        {response.status} {response.status_text}
                      </span>
                      <span className="pill mono">
                        <IconClock size={12} />
                        {response.elapsed_ms} ms
                      </span>
                      <span className="pill mono">{formatBytes(response.size_bytes)}</span>
                      {response.truncated && (
                        <span className="tag badge-warn">
                          <IconAlert size={12} />
                          {tr.http.truncated2Mb}
                        </span>
                      )}
                    </div>

                    <div className="row">
                      {responseTab === "body" && parsedResponseBody.isJson && (
                        <button
                          type="button"
                          className="ghost small"
                          onClick={() => setPrettyResponse((v) => !v)}
                        >
                          {prettyResponse ? tr.common.viewRaw : tr.common.formatJson}
                        </button>
                      )}
                      <button type="button" onClick={() => void handleCopyResponse()}>
                        {copiedResponse ? <IconCheck size={14} /> : <IconCopy size={14} />}
                        {copiedResponse ? tr.common.copied2 : tr.common.copyResponse}
                      </button>
                    </div>
                  </div>

                  {response.truncated && (
                    <div className="banner warning small">
                      <IconAlert size={14} />
                      <span>
                        {tr.http.responseExceeded2MbLimitAnd}
                      </span>
                    </div>
                  )}

                  {parsedResponseBody.isJson && (
                    <div className="toolbar-card http-capture-bar">
                      <div className="row" style={{ gap: 8, width: "100%", justifyContent: "space-between" }}>
                        <span className="small" style={{ fontWeight: 600 }}>
                          {tr.http.captureValueTo}
                        </span>

                        {tokenCandidates.length > 0 && (
                          <div className="row chips" style={{ gap: 6 }}>
                            {tokenCandidates.map((cand) => (
                              <button
                                key={`${cand.path}-${cand.targetVar}`}
                                type="button"
                                className="chip mono"
                                disabled={capturing}
                                onClick={() => handleQuickCandidateCapture(cand)}
                                title={tr.http.saveToInEnvironment({ path: cand.path, targetVar: cand.targetVar, activeEnv })}
                              >
                                {tr.http.capture(cand.path, `{{${cand.targetVar}}}`)}
                              </button>
                            ))}
                          </div>
                        )}
                      </div>

                      <div className="row" style={{ gap: 8, width: "100%" }}>
                        <input
                          type="text"
                          className="mono grow"
                          value={capturePath}
                          onChange={(e) => {
                            setCapturePath(e.target.value);
                            if (captureError) setCaptureError(null);
                          }}
                          placeholder={tr.http.accessTokenOrDataUserId}
                          aria-label={tr.http.jsonPathToCapture}
                        />
                        <span className="muted">→</span>
                        <input
                          type="text"
                          className="mono"
                          value={captureVarKey}
                          onChange={(e) => {
                            setCaptureVarKey(e.target.value);
                            if (captureError) setCaptureError(null);
                          }}
                          placeholder="token"
                          aria-label={tr.http.targetVariableName}
                          style={{ width: 150 }}
                        />
                        <label className="row small" style={{ flexDirection: "row", alignItems: "center", gap: 5 }}>
                          <input
                            type="checkbox"
                            checked={captureSecret}
                            onChange={(e) => setCaptureSecret(e.target.checked)}
                            style={{ minHeight: 0 }}
                          />
                          {tr.http.secret}
                        </label>
                        <button
                          type="button"
                          className="start"
                          onClick={handleManualCapture}
                          disabled={capturing || !capturePath.trim() || !captureVarKey.trim()}
                        >
                          <IconCheck size={14} />
                          {tr.http.saveTo(`{{${activeEnv}}}`)}
                        </button>
                      </div>

                      {manualCaptureResult.found && (
                        <div className="small muted mono ellipsis" style={{ width: "100%" }}>
                          {tr.http.preview} {captureSecret ? "••••••" : manualCaptureResult.value}
                        </div>
                      )}

                      {captureFeedback && (
                        <div className="banner success small" style={{ width: "100%" }}>
                          <IconCheck size={14} />
                          <span>{captureFeedback}</span>
                        </div>
                      )}

                      {captureError && (
                        <div className="banner danger small" style={{ width: "100%" }}>
                          <IconAlert size={14} />
                          <span className="grow">{captureError}</span>
                        </div>
                      )}
                    </div>
                  )}

                  <div className="tabs" role="tablist" aria-label={tr.http.responseTabs}>
                    <button
                      type="button"
                      role="tab"
                      aria-selected={responseTab === "body"}
                      className={responseTab === "body" ? "active" : ""}
                      onClick={() => setResponseTab("body")}
                    >
                      Body
                    </button>
                    <button
                      type="button"
                      role="tab"
                      aria-selected={responseTab === "headers"}
                      className={responseTab === "headers" ? "active" : ""}
                      onClick={() => setResponseTab("headers")}
                    >
                      Headers
                      <span className="tab-count">{response.headers.length}</span>
                    </button>
                  </div>

                  {responseTab === "body" ? (
                    response.body.length === 0 ? (
                      <div className="empty http-response-empty">
                        <p className="muted small">{tr.http.emptyResponseBody}</p>
                      </div>
                    ) : (
                      <pre className="mono http-response-body">{displayedResponseBody}</pre>
                    )
                  ) : response.headers.length === 0 ? (
                    <div className="empty http-response-empty">
                      <p className="muted small">{tr.http.noHeadersReturnedInResponse}</p>
                    </div>
                  ) : (
                    <div className="http-response-headers-wrap">
                      <table className="http-headers-table">
                        <thead>
                          <tr>
                            <th>Header</th>
                            <th>{tr.http.value}</th>
                          </tr>
                        </thead>
                        <tbody>
                          {response.headers.map((pair, idx) => (
                            <tr key={`${pair.key}-${idx}`}>
                              <td className="mono small">{pair.key}</td>
                              <td className="mono small wrap">{pair.value}</td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                  )}
                </>
              )}
            </div>
          </section>
        </div>
      )}

      {confirmDelete && (
        <div
          className="overlay"
          onClick={() => {
            if (!deleting) setConfirmDelete(null);
          }}
        >
          <div
            className="modal"
            role="alertdialog"
            aria-modal="true"
            aria-label={tr.http.deleteSavedRequest}
            onClick={(e) => e.stopPropagation()}
          >
            <h2>{tr.http.deleteSavedRequest}</h2>
            <p className="muted">
              {tr.http.areYouSureYouWantTo}{" "}
              <strong style={{ color: "var(--text)" }}>{confirmDelete.name}</strong> (
              <span className="mono">{confirmDelete.method} {confirmDelete.url}</span>)?
            </p>
            <div className="row end">
              <button
                type="button"
                className="ghost"
                onClick={() => setConfirmDelete(null)}
                disabled={deleting}
              >
                {tr.common.cancel}
              </button>
              <button
                type="button"
                className="stop"
                onClick={() => void handleDeleteConfirmed()}
                disabled={deleting}
              >
                <IconTrash size={14} />
                {deleting ? tr.common.deleting : tr.common.delete}
              </button>
            </div>
          </div>
        </div>
      )}

      {varsModalOpen && (
        <div
          className="overlay"
          onClick={() => {
            if (!savingVar) setVarsModalOpen(false);
          }}
        >
          <div
            className="modal wide http-vars-modal"
            role="dialog"
            aria-modal="true"
            aria-label={tr.http.environmentVariables}
            onClick={(e) => e.stopPropagation()}
          >
            <div className="row" style={{ justifyContent: "space-between" }}>
              <div className="row" style={{ gap: 8 }}>
                <IconEnv size={16} />
                <h2>{tr.http.environmentVariables2}</h2>
              </div>
              <button
                type="button"
                className="ghost icon-btn"
                onClick={() => setVarsModalOpen(false)}
                disabled={savingVar}
                aria-label={tr.http.closeVariablesDialog}
              >
                <IconX size={15} />
              </button>
            </div>

            <div className="row" style={{ justifyContent: "space-between" }}>
              <div className="row chips" style={{ gap: 6 }}>
                {availableEnvs.map((envName) => (
                  <button
                    key={envName}
                    type="button"
                    className={`pick mono${modalEnv === envName ? " active" : ""}`}
                    onClick={() => {
                      setModalEnv(envName);
                      setActiveEnv(envName);
                      if (editingVarId !== null) handleResetVarForm();
                    }}
                  >
                    {envName}
                  </button>
                ))}
              </div>

              <div className="row" style={{ gap: 6 }}>
                <input
                  type="text"
                  className="mono"
                  value={newEnvInput}
                  onChange={(e) => setNewEnvInput(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      handleCreateCustomEnv();
                    }
                  }}
                  placeholder={tr.http.newEnvironment}
                  aria-label={tr.http.createNewEnvironment}
                  style={{ width: 150 }}
                />
                <button type="button" onClick={handleCreateCustomEnv} disabled={!newEnvInput.trim()}>
                  <IconPlus size={13} />
                  {tr.http.createEnv}
                </button>
              </div>
            </div>

            {varsError && (
              <div className="banner danger small">
                <IconAlert size={14} />
                <span className="grow">{varsError}</span>
              </div>
            )}

            <div className="toolbar-card" style={{ flexDirection: "column", alignItems: "stretch" }}>
              <div className="row" style={{ justifyContent: "space-between" }}>
                <strong className="small">
                  {editingVarId !== null ? tr.http.editVariable : tr.http.newVariableIn(modalEnv)}
                </strong>
                {editingVarId !== null && (
                  <button type="button" className="ghost small" onClick={handleResetVarForm}>
                    {tr.http.cancelEditing}
                  </button>
                )}
              </div>

              <div className="row" style={{ gap: 8 }}>
                <input
                  type="text"
                  className="mono"
                  value={varKeyInput}
                  onChange={(e) => setVarKeyInput(e.target.value)}
                  placeholder={tr.http.keyEGBaseUrl}
                  aria-label={tr.http.variableName}
                  style={{ width: 180 }}
                />
                <input
                  type={varSecretInput ? "password" : "text"}
                  className="mono grow"
                  value={varValueInput}
                  onChange={(e) => setVarValueInput(e.target.value)}
                  placeholder={tr.http.valueEGHttpLocalhost8000}
                  aria-label={tr.http.variableValue}
                />
                <label className="row small" style={{ flexDirection: "row", alignItems: "center", gap: 5 }}>
                  <input
                    type="checkbox"
                    checked={varSecretInput}
                    onChange={(e) => setVarSecretInput(e.target.checked)}
                    style={{ minHeight: 0 }}
                  />
                  {tr.http.secret}
                </label>
                <button
                  type="button"
                  className="start"
                  onClick={() => void handleSaveVar()}
                  disabled={savingVar || !varKeyInput.trim()}
                >
                  <IconCheck size={14} />
                  {savingVar ? tr.common.saving : editingVarId !== null ? tr.common.refresh : tr.common.add}
                </button>
              </div>
            </div>

            {loadingVars ? (
              <div className="muted small">{tr.http.loadingVariables}</div>
            ) : modalEnvVars.length === 0 ? (
              <div className="empty">
                <p className="muted small">
                  {tr.http.noVariablesInEnvironment(modalEnv)}.
                </p>
              </div>
            ) : (
              <table>
                <thead>
                  <tr>
                    <th>{tr.common.key}</th>
                    <th>{tr.http.value}</th>
                    <th style={{ width: 110 }}>{tr.common.type}</th>
                    <th style={{ width: 110 }} aria-label={tr.http.actions} />
                  </tr>
                </thead>
                <tbody>
                  {modalEnvVars.map((item) => {
                    const revealed = revealedVarIds.includes(item.id);
                    return (
                      <tr key={item.id}>
                        <td className="mono small">{`{{${item.key}}}`}</td>
                        <td className="mono small wrap">
                          {item.secret && !revealed ? "••••••••••••" : item.value || <span className="muted">{tr.common.empty2}</span>}
                        </td>
                        <td>
                          {item.secret ? (
                            <span className="tag">
                              <IconLock size={11} />
                              {tr.http.secret}
                            </span>
                          ) : (
                            <span className="muted small">{tr.common.default2}</span>
                          )}
                        </td>
                        <td>
                          <div className="row" style={{ justifyContent: "flex-end", gap: 4 }}>
                            {item.secret && (
                              <button
                                type="button"
                                className="ghost icon-btn"
                                onClick={() => toggleRevealVar(item.id)}
                                title={revealed ? tr.common.hideValue : tr.common.revealValue}
                                aria-label={revealed ? tr.common.hideValue : tr.common.revealValue}
                              >
                                {revealed ? <IconEyeOff size={13} /> : <IconEye size={13} />}
                              </button>
                            )}
                            <button
                              type="button"
                              className="ghost icon-btn"
                              onClick={() => handleStartEditVar(item)}
                              title={tr.http.edit(item.key)}
                              aria-label={tr.http.edit(item.key)}
                            >
                              <IconEdit size={13} />
                            </button>
                            <button
                              type="button"
                              className="ghost icon-btn"
                              onClick={() => void handleDeleteVar(item.id)}
                              title={tr.http.delete2(item.key)}
                              aria-label={tr.http.delete2(item.key)}
                            >
                              <IconTrash size={13} />
                            </button>
                          </div>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            )}
          </div>
        </div>
      )}

      {curlModalOpen && (
        <div
          className="overlay"
          onClick={() => {
            if (!parsingCurl) setCurlModalOpen(false);
          }}
        >
          <div
            className="modal wide"
            role="dialog"
            aria-modal="true"
            aria-label={tr.http.importCurl}
            onClick={(e) => e.stopPropagation()}
          >
            <div className="row" style={{ justifyContent: "space-between" }}>
              <div className="row" style={{ gap: 8 }}>
                <IconCode size={16} />
                <h2>{tr.http.importCurlCommand}</h2>
              </div>
              <button
                type="button"
                className="ghost icon-btn"
                onClick={() => setCurlModalOpen(false)}
                disabled={parsingCurl}
                aria-label={tr.http.closeCurlDialog}
              >
                <IconX size={15} />
              </button>
            </div>

            <p className="muted small" style={{ margin: 0 }}>
              {tr.http.pasteCurlCommandBelowToFill}
            </p>

            {curlError && (
              <div className="banner danger small">
                <IconAlert size={14} />
                <span className="grow">{curlError}</span>
              </div>
            )}

            <textarea
              className="mono"
              rows={7}
              value={curlRaw}
              onChange={(e) => {
                setCurlRaw(e.target.value);
                if (curlError) setCurlError(null);
              }}
              placeholder={
                'curl -X POST http://localhost:8080/api/login \\\n  -H "Content-Type: application/json" \\\n  -d \'{"email":"dev@local","password":"123"}\''
              }
              aria-label={tr.http.curlCommand}
            />

            <div className="row end">
              <button
                type="button"
                className="ghost"
                onClick={() => setCurlModalOpen(false)}
                disabled={parsingCurl}
              >
                {tr.common.cancel}
              </button>
              <button
                type="button"
                className="primary"
                onClick={() => void handleParseCurl()}
                disabled={parsingCurl || !curlRaw.trim()}
              >
                <IconCode size={14} />
                {parsingCurl ? tr.http.parsing : tr.http.importIntoTheEditor}
              </button>
            </div>
          </div>
        </div>
      )}

      {openApiModalOpen && (
        <div
          className="overlay"
          onClick={() => {
            if (!importingOpenApi) setOpenApiModalOpen(false);
          }}
        >
          <div
            className="modal wide"
            role="dialog"
            aria-modal="true"
            aria-label={tr.http.importOpenapiSwagger}
            onClick={(e) => e.stopPropagation()}
          >
            <div className="row" style={{ justifyContent: "space-between" }}>
              <div className="row" style={{ gap: 8 }}>
                <IconDownload size={16} />
                <h2>{tr.http.importOpenapiSwagger}</h2>
              </div>
              <button
                type="button"
                className="ghost icon-btn"
                onClick={() => setOpenApiModalOpen(false)}
                disabled={importingOpenApi}
                aria-label={tr.http.closeOpenapiDialog}
              >
                <IconX size={15} />
              </button>
            </div>

            <div className="row" style={{ gap: 6 }}>
              <button
                type="button"
                className={`pick${openApiMode === "url" ? " active" : ""}`}
                onClick={() => setOpenApiMode("url")}
              >
                {tr.http.localUrl}
              </button>
              <button
                type="button"
                className={`pick${openApiMode === "json" ? " active" : ""}`}
                onClick={() => setOpenApiMode("json")}
              >
                {tr.http.pasteJson}
              </button>
            </div>

            {openApiMode === "url" ? (
              <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                <div className="row" style={{ gap: 8 }}>
                  <input
                    type="text"
                    className="mono grow"
                    value={openApiUrl}
                    onChange={(e) => setOpenApiUrl(e.target.value)}
                    placeholder="http://localhost:8000/openapi.json"
                    aria-label={tr.http.openapiSpecUrl}
                  />
                  <button
                    type="button"
                    className="start"
                    onClick={() => void handleParseOpenApi()}
                    disabled={parsingOpenApi || !openApiUrl.trim()}
                  >
                    <IconSearch size={14} />
                    {parsingOpenApi ? tr.common.loading : tr.http.loadEndpoints}
                  </button>
                </div>

                {portShortcuts.length > 0 && (
                  <div className="row chips" style={{ gap: 6 }}>
                    <span className="small muted">{tr.common.suggestions}</span>
                    {portShortcuts.map((shortcut) => (
                      <button
                        key={shortcut.key}
                        type="button"
                        className="chip mono"
                        onClick={() => setOpenApiUrl(`http://localhost:${shortcut.port}/openapi.json`)}
                      >
                        :{shortcut.port}/openapi.json
                      </button>
                    ))}
                  </div>
                )}
              </div>
            ) : (
              <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                <textarea
                  className="mono"
                  rows={6}
                  value={openApiJson}
                  onChange={(e) => setOpenApiJson(e.target.value)}
                  placeholder='{"openapi":"3.0.0","paths":{"/health":{"get":{"summary":"Healthcheck"}}}}'
                  aria-label={tr.http.openapiOrSwaggerJson}
                />
                <div className="row end">
                  <button
                    type="button"
                    className="start"
                    onClick={() => void handleParseOpenApi()}
                    disabled={parsingOpenApi || !openApiJson.trim()}
                  >
                    <IconSearch size={14} />
                    {parsingOpenApi ? tr.common.analyzing : tr.http.analyzeJson}
                  </button>
                </div>
              </div>
            )}

            {openApiError && (
              <div className="banner danger small">
                <IconAlert size={14} />
                <span className="grow">{openApiError}</span>
              </div>
            )}

            {openApiEndpoints.length > 0 && (
              <>
                <div className="row" style={{ justifyContent: "space-between", gap: 8 }}>
                  <input
                    type="text"
                    className="grow"
                    value={openApiSearch}
                    onChange={(e) => setOpenApiSearch(e.target.value)}
                    placeholder={tr.http.filterEndpointsByNameMethodOr}
                    aria-label={tr.http.filterOpenapiEndpoints}
                  />
                  <button type="button" className="ghost small" onClick={handleSelectAllFilteredOpenApi}>
                    {tr.http.selectDeselectFiltered}
                  </button>
                </div>

                <div className="http-import-list">
                  {filteredOpenApiEndpoints.length === 0 ? (
                    <div className="muted small">{tr.http.noEndpointsMatchFilter}</div>
                  ) : (
                    filteredOpenApiEndpoints.map(({ item, idx }) => {
                      const checked = selectedEndpointIndices.includes(idx);
                      return (
                        <div key={`${item.method}-${item.url}-${idx}`} className="row http-import-item">
                          <input
                            type="checkbox"
                            checked={checked}
                            onChange={() => toggleOpenApiSelection(idx)}
                            aria-label={tr.http.select(item.method, item.url)}
                            style={{ minHeight: 0 }}
                          />
                          <span className={`http-method-badge mono ${methodClass(item.method)}`}>
                            {normalizeMethod(item.method)}
                          </span>
                          <div className="grow" style={{ minWidth: 0 }}>
                            <div className="ellipsis" style={{ fontWeight: 600, fontSize: 12.5 }}>
                              {item.name || item.url}
                            </div>
                            <div className="mono small muted ellipsis">{item.url}</div>
                          </div>
                          <button
                            type="button"
                            className="ghost small"
                            onClick={() => handleLoadOpenApiEndpoint(item)}
                          >
                            {tr.http.loadIntoTheEditor}
                          </button>
                        </div>
                      );
                    })
                  )}
                </div>

                <div className="row end">
                  <button
                    type="button"
                    className="ghost"
                    onClick={() => setOpenApiModalOpen(false)}
                    disabled={importingOpenApi}
                  >
                    {tr.common.close}
                  </button>
                  <button
                    type="button"
                    className="primary"
                    onClick={() => void handleImportSelectedOpenApi()}
                    disabled={importingOpenApi || selectedEndpointIndices.length === 0}
                  >
                    <IconDownload size={14} />
                    {importingOpenApi
                      ? tr.common.importing
                      : tr.http.importSelected(selectedEndpointIndices.length)}
                  </button>
                </div>
              </>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
