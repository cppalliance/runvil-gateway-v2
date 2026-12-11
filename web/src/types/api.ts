// Made by `cargo xtask docs` from docs/openapi.json; do not edit by hand.
// The Gateway's answers and request bodies (E-2.1), as TypeScript types;
// each operation's answer and body are in operations.ts, exported from here too.

/** One alias (E-1.11). */
export interface Alias {
  revision: string;
  alias: NamedEntry;
  running: Record<string, unknown> | null;
}

/** A removal's answers, for the OpenAPI document only. */
export type AliasRemoveResult = AliasRemovedStaged | DryRunAnswer;

/** What a removal removed (E-1.6). */
export interface AliasRemoved {
  alias: string;
}

/** A removal's answer (E-1.6). */
export interface AliasRemovedStaged {
  staged: string[];
  revision: string;
  removed: AliasRemoved;
}

/** A write's answer (E-1.6). */
export interface AliasStaged {
  staged: string[];
  revision: string;
  alias: NamedEntry;
}

/** An [[alias]] entry's keys: name (1 to 64 letters, digits, '.', '_' or '-') and model, the model it stands for. */
export type AliasValues = Record<string, unknown>;

/** A write's answers, for the OpenAPI document only. */
export type AliasWriteResult = AliasStaged | DryRunAnswer;

/** The list (E-1.11). */
export interface Aliases {
  revision: string;
  aliases: NamedEntry[];
}

/** One entry of the list: a local model's, an online model's or a live-transcription model's. */
export type AnyModelListEntry = ModelListEntry | OnlineModelListEntry | SpeechModelListEntry;

/** The create answer: the row and the key, shown only here. */
export interface ApiKeyCreated {
  id: string;
  name: string;
  key: string;
  hint: string;
  scope: ApiKeyScope;
  created_at: string;
  expires_at: string | null;
}

/** The list's answer. */
export interface ApiKeyList {
  keys: NamedKey[];
}

/** What `POST /admin/api-keys` takes. */
export interface ApiKeyRequest {
  name: string;
  expires_at?: string | null;
  scope?: ApiKeyScope | null;
}

/** The revoke answer. */
export interface ApiKeyRevoked {
  revoked: string;
}

/** A named key's scope (E-1.17): what it may do (E-1.18). */
export type ApiKeyScope = "read" | "stage" | "admin";

/** When a change takes effect (S-2.6). */
export type Applies = "apply" | "next_request" | "next_load" | "next_download" | "next_start";

/** `POST /admin/config-apply`'s answer (S-2.9). */
export interface ApplyAnswer {
  applied: boolean;
  reloaded: boolean;
  restart_required: boolean;
  revision: string;
}

/** `DELETE /admin/downloads/{id}`'s body (S-18.17). */
export interface CancelledDownload {
  cancelled: boolean;
  id: number;
}

/** One graphics card (S-12.9). */
export interface Card {
  index: number;
  device: string;
  vendor: string;
  backend: string;
  name: string;
  total_bytes: number;
  free_bytes: number;
  integrated: boolean | null;
}

/** The check's answer (S-11.22). */
export interface ChatTemplateCheck {
  valid: boolean;
  error: string | null;
}

/** The chat template to check (S-11.22). */
export interface CheckRequest {
  template?: string | null;
}

/** `DELETE /admin/requests`'s answer (S-21.23). */
export interface Cleared {
  cleared: boolean;
}

/** `GET /admin/config`'s body (S-2.6). */
export interface ConfigAnswer {
  config: Record<string, unknown>;
  settings: Record<string, SettingEntry>;
  revision: string;
}

/** `GET /admin/config-dirty`'s answer (S-2.8). */
export interface ConfigDirty {
  dirty: boolean;
  files: string[];
  sections: string[];
  revision: string;
}

/** What an entry records (E-1.19's `action`). */
export type ConfigLogAction = "stage" | "revert" | "apply" | "file_changed" | "api_key_create" | "api_key_revoke";

/** Who made a change (E-1.19's `by`). */
export interface ConfigLogBy {
  kind: ConfigLogByKind;
  name: string | null;
  via: StagedVia | null;
}

/** Who made a change, by kind. */
export type ConfigLogByKind = "page" | "gateway_key" | "named_key" | "file";

/** One entry of the change log (E-1.19), for the OpenAPI document only: the route answers the entries as the file holds them. */
export interface ConfigLogEntry {
  at: string;
  action: ConfigLogAction;
  by: ConfigLogBy;
  revision: string;
  changes: StagedChange[];
  id: string | null;
  name: string | null;
  scope: string | null;
}

/** The processor: `{"logical_cores", "physical_cores"}`, each null when the system does not say. */
export interface Cpu {
  logical_cores: number | null;
  physical_cores: number | null;
}

/** The drive reading: all four fields, or all null when a folder on the way cannot be read or no drive holds it. */
export interface Disk {
  path: string | null;
  total_gb: number | null;
  free_gb: number | null;
  percent_used: number | null;
}

/** One row of `GET /admin/downloads` (S-18.16), in its order. */
export interface Download {
  id: number | null;
  source: string;
  status: string;
  error: string | null;
  bytes_done: number;
  bytes_total: number;
  fraction: number | null;
  bytes_per_second: number;
  eta_seconds: number | null;
  model: string | null;
  started_by: string;
}

/** `GET /admin/downloads`'s body (S-18.16). */
export interface DownloadList {
  downloads: Download[];
}

/** A download to start (S-18.15). */
export interface DownloadRequest {
  source: string;
  mmproj?: boolean | null;
  target_dir?: string | null;
}

/** The answer to a dry run (E-1.4). */
export interface DryRunAnswer {
  dry_run: boolean;
  revision: string;
  changes: StagedChange[];
  restart_required: boolean;
  kept_from_disk?: string[];
  secrets_missing?: string[];
}

/** S-15.41's answer. */
export interface EmbeddingModelChoice {
  model: string;
  repo: string | null;
  files: string[] | null;
  on_disk: boolean;
  size_bytes: number | null;
  error: string | null;
}

/** S-15.40's answer. */
export interface EmbeddingModelState {
  embedding_model: string;
  gguf_repo: string;
  default_model: string;
  default_gguf_repo: string;
  custom: boolean;
  loaded: boolean;
  helper_loaded: boolean;
  device: string;
}

/** One connection (S-16.26), its key only as `status` and `hint`. */
export interface Endpoint {
  id: string;
  protocol: string;
  base_url: string;
  status: SecretStatus;
  hint: string | null;
  models: EndpointModel[];
}

/** `POST /admin/endpoints/{id}`'s body (S-16.27), for the OpenAPI document only: the route reads the body itself. */
export interface EndpointConnect {
  api_key?: string | null;
  base_url?: string | null;
  models?: unknown[] | null;
}

/** A connect's answers, for the OpenAPI document only. */
export type EndpointConnectResult = EndpointStaged | DryRunAnswer;

/** One connection with its headers (values shown as `"***"`). */
export interface EndpointDetail {
  id: string;
  protocol: string;
  base_url: string;
  status: SecretStatus;
  hint: string | null;
  models: EndpointModel[];
  headers: Record<string, unknown>;
}

/** A disconnect's answers, for the OpenAPI document only. */
export type EndpointDisconnectResult = EndpointRemoved | DryRunAnswer;

/** One connection as it will be once applied, with how it differs from what runs (E-1.6). */
export interface EndpointItem {
  id: string;
  protocol: string;
  base_url: string;
  status: SecretStatus;
  hint: string | null;
  models: EndpointModel[];
  headers: Record<string, unknown>;
  pending: EntryPending | null;
}

/** `GET /admin/endpoints`' answer (S-16.26, E-1.1). */
export interface EndpointList {
  revision: string;
  supported: Record<string, string>;
  endpoints: Endpoint[];
}

/** One online model of a connection. */
export interface EndpointModel {
  name: string;
  upstream: string;
}

/** `GET /admin/endpoints/{id}`'s answer (E-1.10). */
export interface EndpointOne {
  revision: string;
  endpoint: EndpointItem;
  running: EndpointDetail | null;
}

/** `PATCH /admin/endpoints/{id}`'s body (E-1.10), for the OpenAPI document only: the route reads the body itself. */
export interface EndpointPatch {
  api_key?: string;
  base_url?: string | null;
  dominion?: string | number | boolean | null | unknown[] | Record<string, unknown>;
  headers?: Record<string, unknown> | null;
  id?: string | null;
  protocol?: string | null;
}

/** A patch's answers, for the OpenAPI document only. */
export type EndpointPatchResult = EndpointPatched | DryRunAnswer;

/** A patch's answer (E-1.6). */
export interface EndpointPatched {
  staged: string[];
  revision: string;
  endpoint: EndpointItem;
}

/** A disconnect's answer (S-16.28). */
export interface EndpointRemoved {
  staged: string[];
  revision: string;
  removed: EndpointRemovedItems;
}

/** What a disconnect removes. */
export interface EndpointRemovedItems {
  endpoint: string;
  models: string[];
  aliases: string[];
}

/** One row of `endpoints`. */
export interface EndpointRow {
  path: string;
  name: string;
  ready: boolean;
  provisioning: boolean;
}

/** A connect's answer (S-16.27). */
export interface EndpointStaged {
  staged: string[];
  revision: string;
  endpoint: Endpoint;
}

/** A row as the routes show it (S-21.15). */
export interface Entry {
  id: string;
  route: string;
  method: string;
  model: string | null;
  with_key: boolean;
  kind: string;
  status: Status2;
  started_at: number;
  updated_at: number;
  finished_at: number | null;
  duration_ms: number;
  prompt_preview: string;
  reply_preview: string;
  prompt_truncated: boolean;
  reply_truncated: boolean;
  prompt_tokens: number | null;
  completion_tokens: number | null;
  total_tokens: number | null;
  tokens_per_second: number | null;
  prompt_tokens_per_second: number | null;
  decode_ms: number | null;
  first_token_ms: number | null;
  stop_reason: string | null;
  error: string | null;
}

/** How an entry differs from what runs (E-1.6). */
export type EntryPending = "added" | "changed" | "removed";

/** `GET /admin/env`'s body (S-2.3). */
export interface EnvAnswer {
  variables: Variable[];
}

/** The envelope's inner object, in the contract's order. */
export interface ErrorDetail {
  message: string;
  type: ErrorType;
  code: string;
  errors?: ErrorProblem[] | null;
  param?: string | null;
  revision?: string | null;
}

/** The error envelope every refusal and failure is answered with (C-11.1). */
export interface ErrorEnvelope {
  error: ErrorDetail;
}

/** One problem of an admin route's refusal (E-1.5). */
export interface ErrorProblem {
  pointer: string;
  message: string;
  hint: string | null;
}

/** The error types of the envelope (C-11.1). */
export type ErrorType = "authentication_error" | "invalid_request_error" | "rate_limit_error" | "server_error";

/** A log's family (S-21.5). */
export type Family = "llama-server" | "gateway";

/** One row in full (S-21.22). */
export interface Full {
  id: string;
  route: string;
  method: string;
  model: string | null;
  with_key: boolean;
  kind: string;
  status: Status2;
  started_at: number;
  updated_at: number;
  finished_at: number | null;
  duration_ms: number;
  prompt_preview: string;
  reply_preview: string;
  prompt_truncated: boolean;
  reply_truncated: boolean;
  prompt_tokens: number | null;
  completion_tokens: number | null;
  total_tokens: number | null;
  tokens_per_second: number | null;
  prompt_tokens_per_second: number | null;
  decode_ms: number | null;
  first_token_ms: number | null;
  stop_reason: string | null;
  error: string | null;
  reply: string;
  prompt: string | null;
}

/** `GET /health`'s body (C-2.1, S-4.15). */
export interface Health {
  status: string;
  models: HealthModel[];
  hf_relay: string | null;
  version?: string | null;
}

/** One model of `/health` (S-4.15). */
export interface HealthModel {
  id: string;
  state: string;
}

/** `GET /admin/hf/token`'s answer (S-17.8). */
export interface HfToken {
  revision: string;
  status: SecretStatus;
  hint: string | null;
  source: Source | null;
  stored: SecretStatus;
}

/** `POST /admin/hf/token/validate`'s answer (S-17.9). */
export interface HfTokenCheck {
  status: HfTokenCheckStatus;
  retry_after_seconds: number | null;
}

/** What the check says (S-17.9). */
export type HfTokenCheckStatus = "missing" | "valid" | "invalid" | "rate_limited" | "unavailable";

/** `PUT /admin/hf/token`'s body (S-17.8), for the OpenAPI document only: the route reads the body itself. */
export interface HfTokenRequest {
  token: string;
}

/** A write's answers, for the OpenAPI document only. */
export type HfTokenResult = HfTokenStaged | DryRunAnswer;

/** A write's answer (S-2.7): the staged files and the revision after it. */
export interface HfTokenStaged {
  staged: string[];
  revision: string;
}

/** The proof. */
export interface IdentityProof {
  proof: string;
  pid: number;
  version: string;
}

/** What `POST /admin/identity` takes. */
export interface IdentityRequest {
  challenge: string;
}

/** The job's state. */
export type JobState = "idle" | "running" | "success" | "error";

/** `gpu_layers` on the load route, for the OpenAPI document only. */
export type Layers = number | string;

/** `GET /admin/library`'s body. */
export interface LibraryList {
  models: LibraryModel[];
}

/** One row of `GET /admin/library` (S-9.7), in its order. */
export interface LibraryModel {
  name: string;
  title: string;
  author: string;
  quant: string;
  repo: string | null;
  downloaded: boolean;
  size_bytes: number;
  location: string | null;
  removable: boolean;
  files: string[] | null;
  added_by: string;
  state: string;
  error: string | null;
  loaded: boolean;
  reload_required: boolean;
  memory_warning: string | null;
}

/** `GET /admin/logs/sources`'s answer (S-21.5). */
export interface Listed {
  sources: Source2[];
  default_source_id: string | null;
  log_dir: string;
}

/** `GET /admin/requests`'s answer (S-21.21). */
export interface Listed2 {
  status: string;
  server_time: number;
  active_model: string | null;
  context_length: number | null;
  active_requests: number;
  queue: Queue | null;
  enabled: boolean;
  entries: Entry[];
}

/** One backend and the latest release's build of it for this computer. */
export interface LlamaBuildOption {
  backend: string;
  available: boolean;
  unavailable_reason: string | null;
  release_tag: string;
  asset: string | null;
  download_size_bytes: number | null;
}

/** `GET /admin/llama/backend`'s answer (S-13.31). */
export interface LlamaBuilds {
  supported: boolean;
  reason: string | null;
  source: string;
  backend: string | null;
  automatic: string;
  installed_tag: string | null;
  backend_choice: string;
  backend_choice_applied: boolean;
  options: LlamaBuildOption[];
  error: string | null;
  job: LlamaJob;
}

/** `POST /admin/llama/install`'s body (S-13.42), for the OpenAPI document only: [`parse`] reads the body itself, so its refusals keep the spec's words. The body may be empty. */
export interface LlamaInstallRequest {
  backend?: string | null;
  confirm_large?: boolean | null;
  replace?: boolean | null;
}

/** `POST /admin/llama/install`'s answer (S-13.42). */
export interface LlamaInstallStarted {
  started: boolean;
  job: LlamaJob;
}

/** The job as the routes show it (S-13.26). */
export interface LlamaJob {
  state: JobState;
  operation: Operation | null;
  requested_backend: string | null;
  message: string | null;
  from_tag: string | null;
  to_tag: string | null;
  reload_required: boolean | null;
  error: string | null;
  progress: number | null;
  phase: string | null;
  started_at: string | null;
  finished_at: string | null;
}

/** The answer of `GET /admin/llama/options` (S-11.14). */
export interface LlamaOptions {
  flags: Record<string, string>;
  managed: string[];
  switch_flags: string[];
  max_bytes: number;
  windows_command_budget: number;
  default_parallel_slots: number;
  parallel_slots_clamped: boolean;
  probe_ok: boolean;
}

/** One change (S-13.29). */
export interface LlamaReleaseChange {
  summary: string;
  links: LlamaReleaseNoteLink[];
}

/** One link in a change (S-13.30): only to `https://github.com/`. */
export interface LlamaReleaseNoteLink {
  label: string;
  url: string;
}

/** `GET /admin/llama/release-notes`'s answer (S-13.28). */
export interface LlamaReleaseNotes {
  matched: boolean;
  installed_tag: string | null;
  latest_tag: string | null;
  changes: LlamaReleaseChange[];
  total_changes: number;
  truncated: boolean;
  release_url: string | null;
  error: string | null;
}

/** `POST /admin/llama/backend`'s answer (S-13.32). */
export interface LlamaSwitch {
  started: boolean;
  reason: string | null;
  message: string | null;
  job: LlamaJob;
}

/** `POST /admin/llama/backend`'s body (S-13.32), for the OpenAPI document only: [`parse`] reads the body itself, so its refusals keep the spec's words. Other keys are ignored. */
export interface LlamaSwitchRequest {
  backend: string;
  confirm_large?: boolean | null;
}

/** `GET /admin/llama/update`'s answer (S-13.24). */
export interface LlamaUpdate {
  supported: boolean;
  reason: string | null;
  source: string;
  release_repo: string;
  installed_tag: string | null;
  installed_at: string | null;
  backend: string | null;
  latest_tag: string | null;
  update_available: boolean;
  stale: boolean;
  age_days: number | null;
  update_size_bytes: number | null;
  error: string | null;
  job: LlamaJob;
}

/** `POST /admin/llama/update`'s body (S-13.25), for the OpenAPI document only: [`parse`] reads the body itself, so its refusals keep the spec's words. The body may be empty. */
export interface LlamaUpdateRequest {
  backend?: string | null;
  confirm_large?: boolean | null;
  force?: boolean | null;
}

/** `POST /admin/llama/update`'s answer (S-13.25). */
export interface LlamaUpdateStarted {
  started: boolean;
  job: LlamaJob;
}

/** `GET /admin/load-progress`'s answer (S-10.22). */
export interface LoadProgress {
  model: string;
  phase: string;
  bytes_loaded: number;
  bytes_total: number;
  fraction: number | null;
  error: string | null;
}

/** The model to load (S-10.5), and its load settings for this load. */
export interface LoadRequest {
  model: string;
  allow_partial_fit?: boolean;
  cache_ram?: number | null;
  cache_type_k?: string | null;
  cache_type_v?: string | null;
  chat_template?: string | null;
  ctx_checkpoints?: number | null;
  gpu_layers?: Layers | null;
  keep_loaded?: boolean;
  memory_mapping?: string | null;
  n_batch?: number | null;
  n_ubatch?: number | null;
  reload?: boolean;
}

/** What a model would load with now (S-9.17). */
export interface LoadSettings {
  context: number | null;
  gpu_layers: ShownLayers;
  parallel: number | null;
  extra_args: string[];
  gpus: number[] | null;
  tensor_split: number[] | null;
}

/** `POST /admin/load-model`'s answer (S-10.5). */
export interface LoadedModel {
  status: string;
  model: string;
  evicted: string[];
  context: number | null;
  max_context: number | null;
  memory_warning: string | null;
  cpu_fallback: string | null;
}

/** One entry (E-1.8). */
export interface LocalModel {
  revision: string;
  local_model: LocalModelEntry;
  running: Record<string, unknown> | null;
}

/** One entry as the settings show it (`env` values as `"***"`, references as written), with how it differs from what runs. */
export interface LocalModelEntry {
  pending: LocalModelPending | null;
}

/** One local model's entry (S-10.25). */
export interface LocalModelEntry2 {
  name: string;
  state: string;
  error: string | null;
  loaded: boolean;
  pid: number | null;
  in_progress: number;
  idle_seconds: number;
  restarts: number;
  bytes_loaded: number;
  bytes_total: number;
  slots: number | null;
  running: number | null;
  waiting: number | null;
  reload_required: boolean;
  recommended_sampling: RecommendedSampling | null;
  context: number | null;
  max_context: number | null;
  memory_warning: string | null;
  cpu_fallback: string | null;
}

/** How an entry differs from what runs (E-1.6). */
export type LocalModelPending = "added" | "changed" | "removed";

/** A removal's answers, for the OpenAPI document only. */
export type LocalModelRemoveResult = LocalModelRemovedStaged | DryRunAnswer;

/** What removing an entry removed with it (E-1.8). */
export interface LocalModelRemoved {
  local_model: string;
  profiles: string[];
  aliases: string[];
}

/** A removal's answer (E-1.8). */
export interface LocalModelRemovedStaged {
  staged: string[];
  revision: string;
  removed: LocalModelRemoved;
}

/** A write's answer (E-1.6). */
export interface LocalModelStaged {
  staged: string[];
  revision: string;
  local_model: LocalModelEntry;
}

/** A [[local_model]] entry's keys, as get_config's config has them (name, source, load settings, sampling defaults, companions). */
export type LocalModelValues = Record<string, unknown>;

/** A write's answers, for the OpenAPI document only. */
export type LocalModelWriteResult = LocalModelStaged | DryRunAnswer;

/** The list (E-1.8). */
export interface LocalModels {
  revision: string;
  local_models: LocalModelEntry[];
}

/** A read's answers. */
export type LocalModelsRead = LocalModels | LocalModel;

/** `GET /admin/config-log`'s answer (E-1.19). */
export interface LogAnswer {
  entries: ConfigLogEntry[];
}

/** `GET /admin/logs`'s answer (S-21.6). */
export interface LogRead {
  status: Status;
  reason: string | null;
  source_id: string | null;
  path: string | null;
  lines: string[];
  cursor: string | null;
  reset: boolean;
  reset_reason: Reset | null;
  dropped_bytes: number;
  truncated_head: boolean;
  more_pending: boolean;
  size_bytes: number;
}

/** `GET /admin/model-chat-template`'s answer (S-9.19). */
export interface ModelChatTemplate {
  model: string;
  chat_template: string | null;
}

/** `GET /admin/model-info`'s answer: a local model's details (S-9.17), or what Hugging Face says about a repo not on the computer (S-9.18). */
export interface ModelInfo {
  model: string;
  name: string | null;
  vision: boolean;
  embedding: boolean;
  gguf: boolean;
  quant: string | null;
  native_context: number | null;
  size_bytes: number | null;
  downloaded: boolean;
  loaded: boolean;
  load_settings: LoadSettings | null;
}

/** The model list (C-5.1). */
export interface ModelList {
  object: string;
  data: AnyModelListEntry[];
}

/** One entry of the list, in S-9.2's order. */
export interface ModelListEntry {
  id: string;
  object: string;
  kind: string;
  description: string;
  context: number;
  thinking: Thinking;
  images: boolean;
  parallel_tool_calls: boolean;
  alias_for?: string | null;
  created?: number | null;
  default_temperature?: number;
  max_output?: number;
  native_context?: number | null;
  owned_by?: string | null;
  quant?: string | null;
}

/** `GET /admin/model-path`'s answer (S-19.30). */
export interface ModelPath {
  path: string;
  folder: boolean;
}

/** One row of the version list (S-17.17), in its order. */
export interface ModelVersion {
  file: string;
  quant: string;
  size_bytes: number;
  download_bytes: number;
  downloaded: boolean;
  partly_downloaded: boolean;
  remaining_bytes: number | null;
  unfinished_transport: string | null;
  resumable: boolean;
  has_update: boolean;
  missing_helper_file: string | null;
  missing_helper_bytes: number;
}

/** The version list (S-17.17). */
export interface ModelVersions {
  repo: string;
  versions: ModelVersion[];
  vision: boolean;
  default_version: string | null;
  from_disk: boolean;
}

/** One entry as the settings show it, with how it differs from what runs. */
export interface NamedEntry {
  pending: EntryPending | null;
}

/** One key as the list shows it: never the key or its hash. */
export interface NamedKey {
  id: string;
  name: string;
  hint: string;
  created_at: string;
  expires_at: string | null;
  expired: boolean;
  scope: ApiKeyScope;
  last_used_at: string | null;
}

/** One entry (E-1.9). */
export interface OnlineModel {
  revision: string;
  model: NamedEntry;
  running: Record<string, unknown> | null;
}

/** An online model's entry (S-9.3): its `[[model]]` entry's fields, with the capability fields it sets. */
export interface OnlineModelListEntry {
  id: string;
  object: string;
  kind: string;
  description: string;
  thinking: string;
  alias_for?: string | null;
  context?: number | null;
  created?: number | null;
  owned_by?: string | null;
}

/** A removal's answers, for the OpenAPI document only. */
export type OnlineModelRemoveResult = OnlineModelRemovedStaged | DryRunAnswer;

/** What a removal removed (E-1.9). */
export interface OnlineModelRemoved {
  model: string;
  aliases: string[];
}

/** A removal's answer (E-1.9). */
export interface OnlineModelRemovedStaged {
  staged: string[];
  revision: string;
  removed: OnlineModelRemoved;
}

/** A write's answer (E-1.6). */
export interface OnlineModelStaged {
  staged: string[];
  revision: string;
  model: NamedEntry;
}

/** A [[model]] entry's keys, as get_config's config has them: name, kind, description, context, thinking, upstream, endpoints and the capability fields. */
export type OnlineModelValues = Record<string, unknown>;

/** A write's answers, for the OpenAPI document only. */
export type OnlineModelWriteResult = OnlineModelStaged | DryRunAnswer;

/** The list (E-1.9). */
export interface OnlineModels {
  revision: string;
  models: NamedEntry[];
}

/** A read's answers. */
export type OnlineModelsRead = OnlineModels | OnlineModel;

/** What the job does. */
export type Operation = "install" | "update" | "switch";

/** `GET /admin/orphans`'s answer (S-19.27). */
export interface Orphans {
  orphans: Record<string, unknown>[];
  total_bytes: number;
}

/** `GET /admin/config-pending`'s answer (S-2.8). */
export interface PendingConfig {
  pending: boolean;
  config: Record<string, unknown> | null;
  changes: StagedChange[];
  restart_required: boolean;
  profile: PendingProfile;
  file_changed_since_staged: boolean;
  revision: string;
}

/** The saved profile selection (C-12.2). */
export interface PendingProfile {
  active_profile: string | null;
}

/** Which pending command to cancel (S-18.36). */
export interface PendingRequest {
  index: number;
}

/** One profile (E-1.12). */
export interface Profile {
  revision: string;
  profile: NamedEntry;
  running: Record<string, unknown> | null;
}

/** A removal's answers, for the OpenAPI document only. */
export type ProfileRemoveResult = ProfileRemovedStaged | DryRunAnswer;

/** What a removal removed (E-1.6). */
export interface ProfileRemoved {
  profile: string;
}

/** A removal's answer (E-1.6). */
export interface ProfileRemovedStaged {
  staged: string[];
  revision: string;
  removed: ProfileRemoved;
}

/** A write's answer (E-1.6). */
export interface ProfileStaged {
  staged: string[];
  revision: string;
  profile: NamedEntry;
}

/** A [[profile]] entry's keys: name and models, the [[local_model]] and [[stt_model]] entries it loads at start-up, in order. */
export type ProfileValues = Record<string, unknown>;

/** A write's answers, for the OpenAPI document only. */
export type ProfileWriteResult = ProfileStaged | DryRunAnswer;

/** `GET /admin/profiles`'s body (C-7.1). */
export interface Profiles {
  profiles: string[];
}

/** The summary: exactly the contract's two fields (C-7.4). */
export interface ProgressSummary {
  busy: boolean;
  text: string;
}

/** The slots, running requests, waiting requests and free slots of the loaded local models (S-21.21, decision 574). */
export interface Queue {
  capacity: number;
  active: number;
  queued: number;
  free: number;
}

/** The answer of both routes (S-18.36). */
export interface QueueCancelled {
  cancelled: boolean;
}

/** The computer's memory: total, and available ("free"). */
export interface Ram {
  total_bytes: number;
  free_bytes: number;
}

/** The five sampling values recommended for a model (S-6.3, S-6.11); built with section 6's recommendation. */
export interface RecommendedSampling {
  temperature: number;
  top_p: number;
  top_k: number;
  min_p: number;
  presence_penalty: number;
}

/** `POST /admin/library/remove-preview`'s answer (S-19.28). */
export interface RemovalPreview {
  repo: string;
  version: string | null;
  freed_bytes: number;
}

/** What to preview the removal of (S-19.28). */
export interface RemovePreviewRequest {
  repo: string;
  version?: string | null;
}

/** The model to remove (S-19.24). */
export interface RemoveRequest {
  model: string;
}

/** `POST /admin/library/remove`'s answer (S-19.24). */
export interface RemovedModel {
  removed: string;
  freed_bytes: number;
}

/** Why a read starts again from the end of the log (S-21.6). */
export type Reset = "initial" | "cursor_stale" | "rotated" | "truncated";

/** What to show in the file manager (S-19.31). */
export interface RevealRequest {
  model?: string | null;
  path?: string | null;
}

/** `POST /admin/reveal`'s answer (S-19.31). */
export interface Revealed {
  path: string;
}

/** `POST /admin/config-revert`'s answer (S-2.10). */
export interface RevertAnswer {
  reverted: string[];
  revision: string;
}

/** The answer of `POST /models/load` and `POST /models/unload` (S-4.13). */
export interface RouterDone {
  success: boolean;
  model: string;
}

/** The model to load (S-4.13). */
export interface RouterLoadRequest {
  model: string;
}

/** One local model of `GET /models` (S-4.13). */
export interface RouterModel {
  id: string;
  object: string;
  status: RouterModelStatus;
}

/** `GET /models`'s answer (S-4.13). */
export interface RouterModelList {
  object: string;
  data: RouterModel[];
}

/** A model's state as llama-server's router gives it (S-4.13). */
export interface RouterModelStatus {
  value: string;
}

/** One scan folder in the report (S-19.18). */
export interface ScanFolder {
  path: string;
  subfolders: boolean;
  source: ScanFolderSource;
  status: ScanFolderStatus;
  models: string[];
}

/** Where a scan folder comes from (S-1.5, S-19.18). */
export type ScanFolderSource = "file" | "command_line";

/** A scan folder's status (S-19.18). */
export type ScanFolderStatus = "ok" | "missing" | "permission_denied" | "unreadable" | "partial" | "slow";

/** One secret as `GET /admin/secrets` shows it (E-1.14). */
export interface Secret {
  name: string;
  status: SecretStatus;
  hint: string | null;
  variable: string | null;
  used_by: string[];
  changeable: boolean;
  pending: EntryPending | null;
}

/** `GET /admin/secrets`' answer (E-1.14). */
export interface SecretList {
  revision: string;
  secrets: Secret[];
}

/** `PUT /admin/secrets/{name}`'s body, for the OpenAPI document only: the route reads the body itself. */
export interface SecretRequest {
  value: string;
  variable?: string | null;
}

/** A write's answers, for the OpenAPI document only. */
export type SecretResult = SecretStaged | DryRunAnswer;

/** A write's answer (E-1.6). */
export interface SecretStaged {
  staged: string[];
  revision: string;
  secret: Secret;
}

/** A secret's state (S-2.12). */
export type SecretStatus = "set" | "missing" | "reenter";

/** One setting of a section (E-1.7): its entry as `GET /admin/config` gives it, and its staged value when a staged edit changes it. */
export interface SectionSetting {
  default: string | number | boolean | null | unknown[] | Record<string, unknown>;
  source: Source;
  applies: Applies;
  changeable: boolean;
  address?: string | null;
  error?: string | null;
  exists?: boolean;
  folders?: ScanFolder[] | null;
  free_bytes?: number | null;
  hint?: string | null;
  home_dir?: string;
  hub_dir?: string;
  set_by?: string | null;
  staged?: string | number | boolean | null | unknown[] | Record<string, unknown>;
  state?: State;
  status?: SecretStatus | null;
  value?: string | number | boolean | null | unknown[] | Record<string, unknown>;
  writable?: boolean;
  xet_dir?: string;
}

/** One setting's entry in `GET /admin/config` (S-2.6). */
export interface SettingEntry {
  default: string | number | boolean | null | unknown[] | Record<string, unknown>;
  source: Source;
  applies: Applies;
  changeable: boolean;
  address?: string | null;
  error?: string | null;
  exists?: boolean;
  folders?: ScanFolder[] | null;
  free_bytes?: number | null;
  hint?: string | null;
  home_dir?: string;
  hub_dir?: string;
  set_by?: string | null;
  state?: State;
  status?: SecretStatus | null;
  value?: string | number | boolean | null | unknown[] | Record<string, unknown>;
  writable?: boolean;
  xet_dir?: string;
}

/** `GET /admin/settings/{section}`'s answer (E-1.7). */
export interface SettingsSection {
  revision: string;
  section: string;
  settings: Record<string, SectionSetting>;
}

/** A section write's answers, for the OpenAPI document only. */
export type SettingsSectionResult = SettingsSectionStaged | DryRunAnswer;

/** A section write's answer (E-1.6, E-1.7): the staged files and the section as it now reads. */
export interface SettingsSectionStaged {
  staged: string[];
  revision: string;
  section: string;
  settings: Record<string, SectionSetting>;
}

/** The section's settings by key, as get_config's config has them under the section (a key as "***", a new key's text or null). */
export type SettingsSectionValues = Record<string, unknown>;

/** `gpu_layers` as the settings write it. */
export type ShownLayers = number | string;

/** Where a setting's value comes from (S-2.2). */
export type Source = "command_line" | "file" | "environment" | "stored" | "default";

/** One log source (S-21.5). */
export interface Source2 {
  id: string;
  family: Family;
  label: string;
  path: string;
  size_bytes: number;
  modified_at: number;
  is_current: boolean;
}

/** A live-transcription model's entry (S-9.3, C-5.1): exactly these three fields, with no `context`, so the Harness client skips it (C-5.2). */
export interface SpeechModelListEntry {
  id: string;
  object: string;
  kind: string;
}

/** `speech` in `/admin/status`, in the existing Gateway's shape (S-23.6). */
export interface SpeechStatus {
  configured: boolean;
  ready: boolean;
  gpu: boolean;
}

/** `PUT /admin/config`'s answer (S-2.7). */
export interface StageAnswer {
  staged: string[];
  revision: string;
  kept_from_disk?: string[];
  secrets_missing?: string[];
}

/** A whole configuration to stage (S-2.7). */
export interface StageRequest {
  config: Record<string, unknown>;
  force?: boolean | null;
}

/** `PUT /admin/config`'s answers, for the OpenAPI document only: the staged files, or a dry run's changes (E-1.4). */
export type StageResult = StageAnswer | DryRunAnswer;

/** Who staged a change (E-1.15), as the change log's `by` (E-1.19). */
export interface StagedBy {
  kind: StagedByKind;
  name: string | null;
  via: StagedVia;
}

/** Who a caller is (E-1.19's `kind`). */
export type StagedByKind = "page" | "gateway_key" | "named_key";

/** One change a staged edit makes (S-2.8). */
export interface StagedChange {
  path: string;
  running: string | number | boolean | null | unknown[] | Record<string, unknown>;
  pending: string | number | boolean | null | unknown[] | Record<string, unknown>;
  applies: Applies;
  staged_by: StagedBy | null;
  restart_required: boolean;
  needs_secret: boolean;
  secret?: boolean;
}

/** How a change came (E-1.19's `via`). */
export type StagedVia = "admin_api";

/** The tunnel's state, as `GET /admin/config` reports it (S-3.21). */
export type State = "off" | "starting" | "running" | "failed";

/** What a read found (S-21.6, S-21.9). */
export type Status = "ok" | "empty" | "unreadable";

/** Where a row stands (S-21.19). */
export type Status2 = "running" | "completed" | "error" | "cancelled";

/** The running command that started last (S-18.36). */
export interface StatusActive {
  name: string;
  started_at: number;
}

/** Another running or waiting command (S-18.36). */
export interface StatusPending {
  name: string;
  queued_at: number;
}

/** The command queue's running and waiting commands (S-18.36). */
export interface StatusQueue {
  active: StatusActive | null;
  pending: StatusPending[];
}

/** `GET /admin/status`'s body: the contract's minimum (C-7.2), the fields of S-10.24, `speech` (S-23.6) and `version` (S-4.14). */
export interface StatusReport {
  profile: string | null;
  progress: ProgressSummary;
  models: string[];
  loading_models: string[];
  config_generation: string;
  supervised: boolean;
  model_allowlist: string[] | null;
  local_children: number;
  vram_gb: number;
  queue: StatusQueue;
  endpoints: EndpointRow[];
  speech: SpeechStatus;
  version: string;
  local_models: LocalModelEntry2[];
  loaded: string[];
  max_loaded_models: number;
  co_residency: string;
}

/** One entry (E-1.13). */
export interface SttModel {
  revision: string;
  stt_model: NamedEntry;
  running: Record<string, unknown> | null;
}

/** A removal's answers, for the OpenAPI document only. */
export type SttModelRemoveResult = SttModelRemovedStaged | DryRunAnswer;

/** What a removal removed (E-1.13). */
export interface SttModelRemoved {
  stt_model: string;
  profiles: string[];
}

/** A removal's answer (E-1.13). */
export interface SttModelRemovedStaged {
  staged: string[];
  revision: string;
  removed: SttModelRemoved;
}

/** A write's answer (E-1.6). */
export interface SttModelStaged {
  staged: string[];
  revision: string;
  stt_model: NamedEntry;
}

/** A [[stt_model]] entry's keys, as get_config's config has them: name, role (interim or final), source, sha256, and the accepted vram_gb and dominion. */
export type SttModelValues = Record<string, unknown>;

/** A write's answers, for the OpenAPI document only. */
export type SttModelWriteResult = SttModelStaged | DryRunAnswer;

/** The list (E-1.13). */
export interface SttModels {
  revision: string;
  stt_models: NamedEntry[];
}

/** A read's answers. */
export type SttModelsRead = SttModels | SttModel;

/** `POST /admin/switch-profile`'s answer (C-7.3). */
export interface SwitchAnswer {
  profile: string | null;
  restart_required: boolean;
}

/** The profile to start with next time (C-7.3). */
export interface SwitchRequest {
  name?: string | null;
}

/** `GET /admin/system`'s body (S-12.10). */
export interface SystemReport {
  cpu: Cpu;
  ram: Ram | null;
  disk: Disk;
  gpu_backend: string;
  gpu_source: string;
  gpu_note: string | null;
  gpus: Card[];
  hub: string;
}

/** `thinking` in the model list (S-6.21, C-5.1). */
export type Thinking = "never" | "always" | "switchable";

/** The model to unload (S-10.8). */
export interface UnloadRequest {
  model: string;
  force?: boolean;
}

/** `POST /admin/unload-model`'s answer (S-10.8). */
export interface UnloadedModel {
  status: string;
  model: string;
  was_loaded: boolean;
}

/** The model to check (S-9.20). */
export interface ValidateRequest {
  model: string;
  allow_partial_fit?: boolean;
  keep_loaded?: boolean;
  return_chat_template?: boolean;
}

/** `POST /admin/validate-model`'s answer (S-9.21). */
export interface ValidatedModel {
  valid: boolean;
  message: string;
  model: string;
  loaded: boolean;
  gguf: boolean;
  vision: boolean;
  embedding: boolean;
  native_context: number | null;
  layer_count: number | null;
  expert_layer_count: number | null;
  chat_template: string | null;
  quant: string | null;
  downloaded: boolean;
  fits: boolean | null;
  estimate: Record<string, unknown> | null;
  would_unload: string[];
  busy: boolean;
}

/** One variable (S-2.3). */
export interface Variable {
  name: string;
  set: boolean;
  hint: string | null;
  used_by: string[];
}

/** C-6.1's answer. */
export interface WebSearchReply {
  query: string;
  results: WebSearchResult[];
}

/** A web search (C-6.1). */
export interface WebSearchRequest {
  query: string;
  count?: number | null;
  country?: string | null;
  exclude_domains?: string[] | null;
  freshness?: string | null;
  include_domains?: string[] | null;
  safesearch?: string | null;
  search_lang?: string | null;
}

/** One cleaned result, its fields in C-6.1's order. */
export interface WebSearchResult {
  title: string;
  url: string;
  description: string;
  extra_snippets: string[];
  age?: string | null;
  site_name?: string | null;
}

export * from "./operations.ts";
