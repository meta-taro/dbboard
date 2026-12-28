// Pure form model for the connection editor. Keeping the validation and the
// DTO-shaping here (I/O-free) means the Svelte component only binds inputs and
// the Tauri command only receives an already-validated payload — mirroring the
// egui `ConnectionsView` split between form state and `ConnectionAdmin` drafts.
//
// The `kind` discriminator values are snake_case to match the backend's
// `#[serde(tag = "kind", rename_all = "snake_case")]` DTOs (src-tauri/lib.rs).

import {
  composeDsn,
  emptyDsnParts,
  sslModeFromQuery,
  usesDsnFields,
  validateDsn,
  type DsnField,
  type DsnParts,
} from './dsn';

export type ConnectionKind =
  | 'turso'
  | 'turso_remote'
  | 'd1'
  | 'postgres'
  | 'mysql'
  // Dolt (ADR-0191): the MySQL adapter under its own name, as Neon is to
  // Postgres. Everything about the form is MySQL's.
  | 'dolt'
  | 'neon'
  | 'supabase'
  | 'aurora_dsql'
  | 'aurora_dsql_iam'
  | 'firestore'
  | 'mongodb'
  // TerminusDB (ADR-0197): a server URL, team, optional database, user and
  // password, read-only over its HTTP API.
  | 'terminusdb'
  // Datomic (ADR-0199): a REST server URL, its storage alias and an optional
  // database. The REST API has no login, so there is no secret.
  | 'datomic'
  // Redis-compatible stores (ADR-0166). Five entries in the picker, one kind on
  // the backend (`redis`): the service is a label and a set of defaults.
  | RedisService;

export type RedisService = 'redis' | 'valkey' | 'memorydb' | 'elasticache' | 'upstash';

export const REDIS_SERVICES: readonly RedisService[] = [
  'redis',
  'valkey',
  'memorydb',
  'elasticache',
  'upstash',
] as const;

export function isRedisKind(kind: ConnectionKind): kind is RedisService {
  return (REDIS_SERVICES as readonly string[]).includes(kind);
}

/** Whether the service only runs in cluster mode, so the form cannot offer
 *  to turn it off. `MemoryDB` is the one (ADR-0166). */
export function alwaysCluster(kind: ConnectionKind): boolean {
  return kind === 'memorydb';
}

// Order shown in the kind picker. `turso` first: it's the zero-credential
// local/libSQL case and the friendliest default. `turso_remote` sits next to it
// because the two are one adapter reached two ways (ADR-0111), and the pair is
// the choice the user is actually making.
export const CONNECTION_KINDS: readonly ConnectionKind[] = [
  'turso',
  'turso_remote',
  'd1',
  'postgres',
  'mysql',
  'dolt',
  'neon',
  'supabase',
  'aurora_dsql',
  'aurora_dsql_iam',
  'firestore',
  'mongodb',
  'terminusdb',
  'datomic',
  ...REDIS_SERVICES,
] as const;

// Every field the union of all kinds can carry. A given kind uses only a
// subset; unused fields stay blank and are ignored by the payload builders.
// `database_id` and `base_url` are shared by D1 and Firestore, which mean
// different things by them but ask for them the same way.
export type FormField =
  | 'id'
  | 'name'
  | 'path'
  | 'account_id'
  | 'database_id'
  | 'base_url'
  | 'token'
  | 'url'
  | 'project_id'
  | 'service_account'
  | 'uri'
  | 'database'
  // Aurora DSQL (IAM). `database` above is shared with MongoDB; the rest are
  // this kind's alone, because it is the only one that stores connection
  // coordinates as fields instead of hiding them inside a URL.
  | 'endpoint'
  | 'region'
  | 'username'
  | 'access_key_id'
  | 'secret_access_key'
  // TerminusDB (ADR-0197). `base_url`, `database` and `username` above are
  // shared; the team and the password are this kind's alone.
  | 'organization'
  | 'password'
  // Datomic (ADR-0199): the storage alias the REST server serves.
  | 'storage';

// Kinds that can front an SSH tunnel (ADR-0069): the TCP/URL-bearing engines.
// Turso (embedded/libSQL HTTP) and D1 (HTTP) have no host:port to forward, so
// the tunnel section is hidden for them — matching the backend's
// `ConnectionKind::supports_ssh_tunnel`.
//
// The Redis-compatible services that live in a private network are here too
// (ADR-0166). Upstash is not: it is reached over the internet, and the backend
// accepts a bastion for it only because all five are one backend kind.
export const SSH_TUNNELABLE_KINDS: readonly ConnectionKind[] = [
  'postgres',
  'mysql',
  'dolt',
  'neon',
  'supabase',
  'aurora_dsql',
  'redis',
  'valkey',
  'memorydb',
  'elasticache',
] as const;

export function supportsSshTunnel(kind: ConnectionKind): boolean {
  return SSH_TUNNELABLE_KINDS.includes(kind);
}

// Backend display slugs (hyphenated — `kind_label` in dbboard-mcp) whose
// entries are owned by `connections.toml` and have no in-app form. The list
// panel takes these from `ConnectionView.kind`, a different namespace from the
// underscored `ConnectionKind` above, which is why this is a plain string.
//
// Empty since ADR-0103 gave `aurora-dsql-iam` a form. Kept rather than deleted
// so the next backend-only kind is one entry here instead of a rediscovery of
// why the Edit button needs a disabled state at all.
const TOML_ONLY_KIND_SLUGS: readonly string[] = [];

/** Whether the edit form can open this connection at all. The backend refuses
 *  the same set; checking here turns "click, then get a red error" into a
 *  disabled button that says why up front. Unknown slugs are treated as
 *  editable so a newly added backend kind is never silently locked out. */
export function isEditableInApp(kindSlug: string): boolean {
  return !TOML_ONLY_KIND_SLUGS.includes(kindSlug);
}

export type SshAuthMethod = 'key' | 'password';
export type SshHostKeyPolicy = 'fingerprint' | 'known_hosts';

// SSH form fields whose blank-ness `validateSsh` reports. Distinct from
// `FormField` because the tunnel section is conditional and its required set
// depends on the chosen auth method and host-key policy.
export type SshFormField =
  | 'ssh_host'
  | 'ssh_port'
  | 'ssh_user'
  | 'ssh_key_path'
  | 'ssh_passphrase'
  | 'ssh_password'
  | 'ssh_fingerprint'
  | 'ssh_known_hosts';

export interface ConnectionForm extends DsnParts {
  id: string;
  name: string;
  kind: ConnectionKind;
  path: string; // turso
  account_id: string; // d1
  database_id: string; // d1
  base_url: string; // d1 (optional)
  token: string; // d1 / turso_remote secret
  // postgres / neon / supabase / aurora_dsql secret — but for `turso_remote` a
  // plain endpoint, with the credential in `token` instead (ADR-0111).
  url: string;
  project_id: string; // firestore
  service_account: string; // firestore secret (service-account JSON)
  uri: string; // mongodb secret (the password rides in the URI's authority)
  database: string; // mongodb (optional) / aurora_dsql_iam (required)
  // Aurora DSQL (IAM). Five plain fields plus one secret: the token is minted
  // from all six at connect time, so unlike every other kind there is no URL to
  // hide the non-secret ones inside.
  endpoint: string;
  region: string;
  username: string;
  access_key_id: string;
  secret_access_key: string; // secret
  organization: string; // terminusdb (optional, blank = admin)
  password: string; // terminusdb secret
  storage: string; // datomic storage alias
  // Firestore only (ADR-0093): connect to the local emulator, which has no
  // credential at all. Distinct from a blank `service_account`, which on edit
  // means "keep the stored one" — so the choice needs its own flag, exactly as
  // an unencrypted SSH key does.
  use_emulator: boolean;
  // Redis-compatible stores only (ADR-0166): connect as a cluster client, which
  // follows the server's redirects and scans every node. Forced on for MemoryDB.
  cluster: boolean;
  // How the DSN is being supplied. `false` (the default on add) means the
  // structured `db_*` parts, which is what every other client asks for; `true`
  // means the raw URL, kept as the escape hatch for what a form can't express
  // (`?sslmode=`, unix sockets, multi-host). An edit starts in URL mode because
  // the stored secret is never returned, so a blank URL means "keep it".
  use_url: boolean;
  // SSH tunnel (ADR-0069). Only meaningful for `SSH_TUNNELABLE_KINDS`; ignored
  // by the payload builders otherwise. `port` is a string in the form and
  // parsed to a number on submit; the passphrase/password are secrets (blank on
  // edit means "keep the stored one").
  ssh_enabled: boolean;
  ssh_host: string;
  ssh_port: string;
  ssh_user: string;
  ssh_auth_method: SshAuthMethod;
  ssh_key_path: string;
  ssh_key_encrypted: boolean; // edit prefill: does the stored key have a passphrase?
  ssh_passphrase: string; // secret
  ssh_password: string; // secret
  ssh_host_key_policy: SshHostKeyPolicy;
  ssh_fingerprint: string;
  ssh_known_hosts: string;
  // Edit-prefill provenance: whether the stored tunnel actually had a
  // key-passphrase / password to *keep*. A blank secret only means "keep" when
  // one of these is true; otherwise the field is required (mirrors the backend's
  // `apply_update_ssh`, which rejects a keep with nothing to keep). Always false
  // on add. Not sent to the backend.
  ssh_had_key_passphrase: boolean;
  ssh_had_password: boolean;
  // Whether the MCP server may write to this connection (ADR-0087). Off on add,
  // and unlike the secret fields it *is* prefilled on edit: it is a permission
  // the user granted, not a credential, so showing its real state is the point.
  mcp_write: boolean;
  // The name an AI agent sees instead of this connection's id *and* name
  // (ADR-0088). Blank means no alias — the agent sees the real id and name.
  // Prefilled on edit for the same reason `mcp_write` is: a box that opened
  // blank would send "" on the next save and quietly drop the alias.
  mcp_alias: string;
  // The identity colour, as one of `CONNECTION_COLORS` (issue #192), or
  // '' for no mark. Prefilled on edit for the same reason the alias is: a
  // picker that always opened on "no colour" would clear the mark on the
  // next save.
  color: string;
  // The identity tag the operator writes — `prod`, `本番`, `staging` — or ''
  // for no mark (ADR-0126). Prefilled for the same reason the colour is, and
  // more urgently: the tag is the half a reader actually reads, so losing it
  // on save leaves a coloured row that no longer says what it is coloured for.
  tag: string;
}

// Non-secret SSH prefill the backend returns alongside the edit fields. Secrets
// (passphrase/password) are never sent back (ADR-0016); `encrypted` tells the
// form whether a stored passphrase exists.
export type SshAuthPrefill =
  | { method: 'key'; key_path: string; encrypted: boolean }
  | { method: 'password' };
export type SshHostKeyPrefill =
  | { policy: 'fingerprint'; fingerprint: string }
  | { policy: 'known_hosts'; known_hosts: string };
export interface SshPrefill {
  host: string;
  port: number;
  user: string;
  auth: SshAuthPrefill;
  host_key: SshHostKeyPrefill;
}

export const DEFAULT_SSH_PORT = 22;

export type EditorMode = 'add' | 'edit';

// Non-secret editable fields the backend returns for the edit form. Secrets
// (D1 token, the Postgres-family URL) are never included — the form leaves
// them blank, which the backend reads as "keep the stored secret". The `ssh`
// block is the tunnel prefill (`null` when no tunnel is configured); the
// backend flattens the `kind` discriminator to the top level, so it sits beside
// these kind fields (matching `EditFieldsResponse` in src-tauri/lib.rs).
export type EditFields = (
  | { kind: 'turso'; path: string }
  // The URL comes back but the auth token does not (ADR-0111) — the endpoint is
  // in `connections.toml` in the clear, the token is in the keychain.
  | { kind: 'turso_remote'; url: string }
  | { kind: 'd1'; account_id: string; database_id: string; base_url: string | null }
  // `use_emulator` is the read-back of "no stored credential" (ADR-0093). It is
  // a mode, not a secret, so unlike the service-account JSON the backend does
  // send it — without it the edit form could not open in the right state.
  | {
      kind: 'firestore';
      project_id: string;
      database_id: string | null;
      base_url: string | null;
      use_emulator: boolean;
    }
  // Only the explicit database name comes back; the URI is the secret
  // (ADR-0096). `null` means the URI's path names it.
  | { kind: 'mongodb'; database: string | null }
  // Everything but the password, which stays in the keychain (ADR-0197).
  | {
      kind: 'terminusdb';
      base_url: string;
      organization: string | null;
      database: string | null;
      user: string;
    }
  // Every field comes back: a Datomic connection has no secret (ADR-0199).
  | { kind: 'datomic'; base_url: string; storage: string; database: string | null }
  // The URL is the secret (ADR-0166); the two settings beside it come back so
  // the form opens on the service and mode it was saved with.
  | { kind: 'redis'; cluster: boolean; service: RedisService }
  // All five come back, the access key id included: it is an identifier the
  // operator has to see to know which key pair they are rotating away from.
  // The secret access key never does (ADR-0016).
  | {
      kind: 'aurora_dsql_iam';
      endpoint: string;
      region: string;
      database: string;
      username: string;
      access_key_id: string;
    }
  | { kind: 'postgres' | 'mysql' | 'dolt' | 'neon' | 'supabase' | 'aurora_dsql' }
) & {
  ssh?: SshPrefill | null;
  dsn?: DsnPrefill | null;
  mcp_write?: boolean;
  mcp_alias?: string | null;
  color?: string | null;
  tag?: string | null;
};

/** The non-secret half of a stored DSN, split apart by the backend so the edit
 *  form can show the same host/port/user/database inputs the add form does
 *  (ADR-0080). There is no password field — that is the point: the credential
 *  stays in the Rust process and is re-attached there on save. */
export interface DsnPrefill {
  host: string;
  /** `null` when the stored URL omitted it, meaning the engine default. */
  port: number | null;
  user: string;
  database: string;
  /** The stored query minus its `?`, so a TLS choice made earlier survives. */
  query: string;
}

export function emptyForm(): ConnectionForm {
  return {
    id: '',
    name: '',
    kind: 'turso',
    path: '',
    account_id: '',
    database_id: '',
    base_url: '',
    token: '',
    url: '',
    project_id: '',
    service_account: '',
    uri: '',
    database: '',
    endpoint: '',
    region: '',
    username: '',
    access_key_id: '',
    secret_access_key: '',
    organization: '',
    storage: '',
    password: '',
    use_emulator: false,
    cluster: false,
    use_url: false,
    ...emptyDsnParts(),
    ssh_enabled: false,
    ssh_host: '',
    ssh_port: String(DEFAULT_SSH_PORT),
    ssh_user: '',
    ssh_auth_method: 'key',
    ssh_key_path: '',
    ssh_key_encrypted: false,
    ssh_passphrase: '',
    ssh_password: '',
    ssh_host_key_policy: 'fingerprint',
    ssh_fingerprint: '',
    ssh_known_hosts: '',
    ssh_had_key_passphrase: false,
    ssh_had_password: false,
    mcp_write: false,
    mcp_alias: '',
    color: '',
    tag: '',
  };
}

const blank = (v: string): boolean => v.trim().length === 0;

// Pasted text routinely carries a leading space or a trailing newline. A URL,
// a path or an identifier can never contain those, so trimming corrects the
// value rather than guessing at it — and a stray space in a base URL otherwise
// surfaces as `builder error`, which names nothing the user can act on.
// Passwords are deliberately excluded: there, a space may be part of the value.
const clean = (v: string): string => v.trim();

// Apply the tunnel prefill (if any) onto a base form. Secrets stay blank so an
// untouched save keeps the stored passphrase/password.
function applySshPrefill(base: ConnectionForm, ssh: SshPrefill | null | undefined): ConnectionForm {
  if (!ssh) return base;
  const next: ConnectionForm = {
    ...base,
    ssh_enabled: true,
    ssh_host: ssh.host,
    ssh_port: String(ssh.port),
    ssh_user: ssh.user,
  };
  if (ssh.auth.method === 'key') {
    next.ssh_auth_method = 'key';
    next.ssh_key_path = ssh.auth.key_path;
    next.ssh_key_encrypted = ssh.auth.encrypted;
    // A stored passphrase exists to keep only for an encrypted key.
    next.ssh_had_key_passphrase = ssh.auth.encrypted;
  } else {
    next.ssh_auth_method = 'password';
    next.ssh_had_password = true;
  }
  if (ssh.host_key.policy === 'fingerprint') {
    next.ssh_host_key_policy = 'fingerprint';
    next.ssh_fingerprint = ssh.host_key.fingerprint;
  } else {
    next.ssh_host_key_policy = 'known_hosts';
    next.ssh_known_hosts = ssh.host_key.known_hosts;
  }
  return next;
}

// Apply the DSN prefill (if any) onto a base form, switching it to the
// structured inputs. The password is deliberately left blank: the backend never
// sends it, and blank is what `keepStoredPassword` reads as "keep".
function applyDsnPrefill(base: ConnectionForm, dsn: DsnPrefill | null | undefined): ConnectionForm {
  if (!dsn) return base;
  return {
    ...base,
    use_url: false,
    db_host: dsn.host,
    db_port: dsn.port === null ? '' : String(dsn.port),
    db_user: dsn.user,
    db_password: '',
    db_name: dsn.database,
    db_ssl: sslModeFromQuery(dsn.query),
  };
}

// Seed the edit form from an existing connection's non-secret fields. Secret
// inputs stay blank so an untouched save keeps the stored secret.
export function formForEdit(id: string, name: string, fields: EditFields): ConnectionForm {
  const base: ConnectionForm = applyDsnPrefill(
    applySshPrefill(
      // Without a DSN prefill, a URL-bearing kind falls back to URL mode: the
      // stored secret is never returned, so a blank URL has to mean "keep it".
      // With one (the normal path since ADR-0080) the parts take over, and edit
      // shows exactly the inputs add does.
      {
        ...emptyForm(),
        id,
        name,
        kind: fields.kind,
        use_url: usesDsnFields(fields.kind),
        // `?? false` rather than a required field: the gate is newer than this
        // form, and a payload without it means "not granted", not "unknown".
        mcp_write: fields.mcp_write ?? false,
        // `null` (no alias stored) and an older backend that omits the key both
        // mean the same thing to the form: an empty box.
        mcp_alias: fields.mcp_alias ?? '',
        // Same reading as the alias: `null` and a key an older backend
        // never sent both mean "unmarked", which is an empty picker and an
        // empty box.
        color: fields.color ?? '',
        tag: fields.tag ?? '',
      },
      fields.ssh,
    ),
    fields.dsn,
  );
  switch (fields.kind) {
    case 'turso':
      return { ...base, path: fields.path };
    case 'turso_remote':
      return { ...base, url: fields.url };
    case 'd1':
      return {
        ...base,
        account_id: fields.account_id,
        database_id: fields.database_id,
        base_url: fields.base_url ?? '',
      };
    case 'firestore':
      return {
        ...base,
        project_id: fields.project_id,
        database_id: fields.database_id ?? '',
        base_url: fields.base_url ?? '',
        use_emulator: fields.use_emulator,
      };
    case 'mongodb':
      return { ...base, database: fields.database ?? '' };
    case 'terminusdb':
      return {
        ...base,
        base_url: fields.base_url,
        organization: fields.organization ?? '',
        database: fields.database ?? '',
        username: fields.user,
      };
    case 'datomic':
      return {
        ...base,
        base_url: fields.base_url,
        storage: fields.storage,
        database: fields.database ?? '',
      };
    // One backend kind opens as whichever of the five services it was saved as.
    case 'redis':
      return { ...base, kind: fields.service, cluster: fields.cluster };
    case 'aurora_dsql_iam':
      return {
        ...base,
        endpoint: fields.endpoint,
        region: fields.region,
        database: fields.database,
        username: fields.username,
        access_key_id: fields.access_key_id,
      };
    default:
      // Postgres-family: only name + the secret url are editable.
      return base;
  }
}

/** Whether the save should keep the password already in the keychain
 *  (ADR-0080).
 *
 *  True exactly when an edit rebuilt its DSN from the structured parts and the
 *  user did not retype the password — which is the normal case, since the
 *  backend never sent it to be prefilled. URL mode has its own keep signal (a
 *  blank URL keeps the whole secret), and on add there is nothing stored to
 *  keep, so a blank password there means the account really has none.
 *
 *  The trade-off: in edit + parts mode a blank box cannot mean "remove the
 *  password". That matches every other secret in this form, and removing one is
 *  rare enough to be worth a delete-and-re-add. */
export function keepStoredPassword(form: ConnectionForm, mode: EditorMode): boolean {
  if (mode !== 'edit' || form.use_url || !usesDsnFields(form.kind)) return false;
  return blank(form.db_password);
}

// The kind-specific fields shown in the form, in display order. `id`/`name`
// are common and handled separately.
export function fieldsForKind(kind: ConnectionKind): FormField[] {
  switch (kind) {
    case 'turso':
      return ['path'];
    // URL then token, in the order they are obtained: the Turso dashboard shows
    // the database URL first and mints the token from that database's page.
    case 'turso_remote':
      return ['url', 'token'];
    case 'd1':
      return ['account_id', 'database_id', 'base_url', 'token'];
    case 'firestore':
      return ['project_id', 'database_id', 'base_url', 'service_account'];
    case 'mongodb':
      return ['uri', 'database'];
    case 'terminusdb':
      return ['base_url', 'organization', 'database', 'username', 'password'];
    case 'datomic':
      return ['base_url', 'storage', 'database'];
    case 'redis':
    case 'valkey':
    case 'memorydb':
    case 'elasticache':
    case 'upstash':
      return ['url'];
    case 'aurora_dsql_iam':
      return ['endpoint', 'region', 'database', 'username', 'access_key_id', 'secret_access_key'];
    case 'postgres':
    case 'mysql':
    case 'dolt':
    case 'neon':
    case 'supabase':
    case 'aurora_dsql':
      return ['url'];
  }
}

// Fields a kind shows but does not require. `base_url` is optional everywhere.
// Firestore adds two more: a blank `database_id` means the project's `(default)`
// database, and a blank `service_account` means the emulator — so Firestore is
// the one kind that can be submitted on `add` with no credential at all.
function optionalFields(kind: ConnectionKind): readonly FormField[] {
  if (kind === 'firestore') {
    return ['base_url', 'database_id', 'service_account'] as const;
  }
  // MongoDB's `database` is optional for a different reason than Firestore's:
  // not a default to fall back on, but that the URI's own path may name it.
  if (kind === 'mongodb') return ['base_url', 'database'] as const;
  // A blank D1 id means the account: every database the token can read
  // (ADR-0188).
  if (kind === 'd1') return ['base_url', 'database_id'] as const;
  // TerminusDB needs its server, so `base_url` is required here; a blank team
  // is `admin`, and a blank database lists the team's databases (ADR-0162).
  if (kind === 'terminusdb') return ['organization', 'database'] as const;
  // Datomic needs its REST server and alias; a blank database lists the
  // alias's databases (ADR-0162).
  if (kind === 'datomic') return ['database'] as const;
  return ['base_url'] as const;
}

// Which of a kind's fields hold secret material (masked input; on edit a blank
// value means "keep the stored secret", never "clear it").
export function secretFields(kind: ConnectionKind): FormField[] {
  switch (kind) {
    case 'd1':
      return ['token'];
    // Only the token. Unlike the Postgres family, this kind's `url` carries no
    // credential — masking it would hide the one field the operator has to read
    // back to confirm they pointed at the right database.
    case 'turso_remote':
      return ['token'];
    case 'firestore':
      return ['service_account'];
    case 'mongodb':
      return ['uri'];
    case 'terminusdb':
      return ['password'];
    // The REST API takes no credential at all.
    case 'datomic':
      return [];
    // The URL carries the ACL user's password.
    case 'redis':
    case 'valkey':
    case 'memorydb':
    case 'elasticache':
    case 'upstash':
      return ['url'];
    // Only the AWS secret access key. The access key id sits beside it in
    // connections.toml in the clear, and masking an identifier the operator has
    // to compare against the AWS console would help nobody.
    case 'aurora_dsql_iam':
      return ['secret_access_key'];
    case 'postgres':
    case 'mysql':
    case 'dolt':
    case 'neon':
    case 'supabase':
    case 'aurora_dsql':
      return ['url'];
    case 'turso':
      return [];
  }
}

// Fields that must be non-blank to submit. See `optionalFields` for the ones a
// kind shows but never requires. On edit, secret fields drop out of the required
// set too: a blank secret keeps the stored one (the existing value is never sent
// back to the form).
export function requiredFields(
  kind: ConnectionKind,
  mode: EditorMode,
  useUrl = true,
): FormField[] {
  const common: FormField[] = mode === 'add' ? ['id', 'name'] : ['name'];
  const secrets = new Set(secretFields(kind));
  const optional = new Set(optionalFields(kind));
  const kindFields = fieldsForKind(kind).filter(
    (f) =>
      !optional.has(f) &&
      !(mode === 'edit' && secrets.has(f)) &&
      // In fields mode the URL is composed, never typed, so it is not an input.
      !(f === 'url' && !useUrl),
  );
  return [...common, ...kindFields];
}

// Returns the fields that fail validation (blank required). Empty ⇒ valid.
export function validate(form: ConnectionForm, mode: EditorMode): FormField[] {
  return requiredFields(form.kind, mode, form.use_url).filter((f) => blank(form[f]));
}

// The DSN parts that fail validation, or empty when the form isn't using them.
// Reported separately from `validate` because the two field sets are disjoint
// and the component highlights them in different sections.
export function validateDsnFields(form: ConnectionForm): DsnField[] {
  if (!usesDsnFields(form.kind) || form.use_url) return [];
  return validateDsn(form, form.kind);
}

// Parse the form's port string, defaulting a blank/invalid value to 22. The
// caller has already validated the range via `validateSsh`; this is the
// coercion used when building the payload.
export function parseSshPort(raw: string): number {
  const n = Number.parseInt(raw.trim(), 10);
  return Number.isFinite(n) && n >= 1 && n <= 65535 ? n : DEFAULT_SSH_PORT;
}

/** Whether the form has enough to go ask the SSH server for its host key.
 *  Only the address is needed — the probe never authenticates — but the port
 *  must be a real one: silently probing 22 because the user typed `2222x`
 *  would pin the fingerprint of a server they are not going to connect to. */
export function canProbeHostKey(form: ConnectionForm): boolean {
  if (!supportsSshTunnel(form.kind) || !form.ssh_enabled) return false;
  if (form.ssh_host_key_policy !== 'fingerprint') return false;
  if (blank(form.ssh_host)) return false;
  const raw = form.ssh_port.trim();
  if (raw.length === 0) return true; // blank means the SSH default
  const n = Number.parseInt(raw, 10);
  return String(n) === raw && n >= 1 && n <= 65535;
}

// Validate the SSH section. Returns the invalid tunnel fields (empty ⇒ valid).
// No-op unless the kind supports a tunnel and the toggle is on. Host-key
// verification is mandatory, so the chosen policy's field is always required.
// Secrets are required only on `add` (on `edit`, a blank keeps the stored one;
// an unencrypted key never needs a passphrase).
export function validateSsh(form: ConnectionForm, mode: EditorMode): SshFormField[] {
  if (!supportsSshTunnel(form.kind) || !form.ssh_enabled) return [];
  const bad: SshFormField[] = [];
  if (blank(form.ssh_host)) bad.push('ssh_host');
  if (blank(form.ssh_user)) bad.push('ssh_user');
  // A non-blank port must be a valid TCP port; blank is allowed (defaults 22).
  if (!blank(form.ssh_port)) {
    const n = Number.parseInt(form.ssh_port.trim(), 10);
    if (!Number.isFinite(n) || n < 1 || n > 65535) bad.push('ssh_port');
  }
  if (form.ssh_auth_method === 'key') {
    if (blank(form.ssh_key_path)) bad.push('ssh_key_path');
    // On add the encrypted checkbox is hidden and a blank passphrase means an
    // unencrypted key, so nothing is required here. On edit, a blank passphrase
    // means "keep" only when the stored key was already encrypted; if the user
    // freshly marks the key encrypted (or switches auth to an encrypted key)
    // there is nothing to keep, so the passphrase is required — matching the
    // backend, which would otherwise reject the save.
    if (
      mode === 'edit' &&
      form.ssh_key_encrypted &&
      blank(form.ssh_passphrase) &&
      !form.ssh_had_key_passphrase
    ) {
      bad.push('ssh_passphrase');
    }
  } else if (blank(form.ssh_password) && (mode === 'add' || !form.ssh_had_password)) {
    // A blank password means "keep" only when a stored password exists (edit of
    // an already password-authed tunnel); otherwise it is required.
    bad.push('ssh_password');
  }
  if (form.ssh_host_key_policy === 'fingerprint') {
    if (blank(form.ssh_fingerprint)) bad.push('ssh_fingerprint');
  } else if (blank(form.ssh_known_hosts)) {
    bad.push('ssh_known_hosts');
  }
  return bad;
}

// Shared host-key payload fragment for both add and edit.
function buildHostKey(form: ConnectionForm): Record<string, unknown> {
  return form.ssh_host_key_policy === 'fingerprint'
    ? { policy: 'fingerprint', fingerprint: form.ssh_fingerprint }
    : { policy: 'known_hosts', known_hosts: form.ssh_known_hosts };
}

// The `ssh` object the `add_connection` command expects (a tagged SshInput), or
// `null` when the kind can't tunnel or the toggle is off. Secrets are inline; a
// blank key passphrase is sent as `null`, meaning the key is unencrypted.
export function buildSshInput(form: ConnectionForm): Record<string, unknown> | null {
  if (!supportsSshTunnel(form.kind) || !form.ssh_enabled) return null;
  const auth =
    form.ssh_auth_method === 'key'
      ? {
          method: 'key',
          key_path: form.ssh_key_path,
          passphrase: blank(form.ssh_passphrase) ? null : form.ssh_passphrase,
        }
      : { method: 'password', password: form.ssh_password };
  return {
    host: form.ssh_host,
    port: parseSshPort(form.ssh_port),
    user: form.ssh_user,
    auth,
    host_key: buildHostKey(form),
  };
}

// The `ssh` object the `update_connection` command expects (a tagged
// SshEditInput). The desktop form always knows the toggle state, so it sends
// `set` (tunnel on) or `disable` (tunnel off) — never `keep`, which exists for
// callers with no tunnel UI. Secrets are keep-or-overwrite: a blank passphrase/
// password is sent as `null`, which the backend reads as "keep the stored one";
// `encrypted` distinguishes an unencrypted key from one whose passphrase is kept.
export function buildSshEditInput(form: ConnectionForm): Record<string, unknown> {
  if (!supportsSshTunnel(form.kind) || !form.ssh_enabled) return { action: 'disable' };
  const auth =
    form.ssh_auth_method === 'key'
      ? {
          method: 'key',
          key_path: form.ssh_key_path,
          encrypted: form.ssh_key_encrypted,
          passphrase: blank(form.ssh_passphrase) ? null : form.ssh_passphrase,
        }
      : {
          method: 'password',
          password: blank(form.ssh_password) ? null : form.ssh_password,
        };
  return {
    action: 'set',
    host: form.ssh_host,
    port: parseSshPort(form.ssh_port),
    user: form.ssh_user,
    auth,
    host_key: buildHostKey(form),
  };
}

// The DSN to send for a URL-bearing kind: the raw URL as typed, or one composed
// from the structured parts. Shared by add and edit — in fields mode an edit is
// a full replacement of the stored secret, never a keep.
function dsnFor(form: ConnectionForm): string {
  return form.use_url ? clean(form.url) : composeDsn(form.kind, form);
}

// The `kind` object the `add_connection` command expects (a tagged KindInput).
// Non-secret optional fields are trimmed to undefined when blank so the
// backend's `none_if_blank` sees them absent.
export function buildKindInput(form: ConnectionForm): Record<string, unknown> {
  switch (form.kind) {
    case 'turso':
      return { kind: 'turso', path: clean(form.path) };
    case 'turso_remote':
      return { kind: 'turso_remote', url: clean(form.url), token: form.token };
    case 'd1':
      return {
        kind: 'd1',
        account_id: clean(form.account_id),
        database_id: clean(form.database_id),
        base_url: blank(form.base_url) ? null : clean(form.base_url),
        token: form.token,
      };
    case 'firestore':
      return {
        kind: 'firestore',
        project_id: clean(form.project_id),
        database_id: blank(form.database_id) ? null : clean(form.database_id),
        base_url: blank(form.base_url) ? null : clean(form.base_url),
        // `null` is the emulator, so the checkbox has to beat anything left in
        // the credential box rather than half-applying the user's choice.
        service_account: firestoreCredential(form),
      };
    case 'mongodb':
      return {
        kind: 'mongodb',
        uri: clean(form.uri),
        // Blank means "the URI's path names it" — not a database called "".
        database: blank(form.database) ? null : clean(form.database),
      };
    case 'redis':
    case 'valkey':
    case 'memorydb':
    case 'elasticache':
    case 'upstash':
      return redisInput(form, clean(form.url));
    case 'terminusdb':
      return terminusInput(form, form.password);
    case 'datomic':
      return datomicInput(form);
    case 'aurora_dsql_iam':
      return {
        kind: 'aurora_dsql_iam',
        endpoint: form.endpoint,
        region: form.region,
        database: form.database,
        username: form.username,
        access_key_id: form.access_key_id,
        secret_access_key: form.secret_access_key,
      };
    case 'postgres':
    case 'mysql':
    case 'dolt':
    case 'neon':
    case 'supabase':
    case 'aurora_dsql':
      return { kind: form.kind, url: dsnFor(form) };
  }
}

// One backend kind for all five services (ADR-0166). MemoryDB is sent as a
// cluster whatever the checkbox says, because that is the only way it runs.
function redisInput(form: ConnectionForm, url: string | null): Record<string, unknown> {
  return {
    kind: 'redis',
    url,
    cluster: form.cluster || alwaysCluster(form.kind),
    service: form.kind,
  };
}

// Shared by add and edit so the two cannot drift: only the password differs,
// and on edit a blank one is `null`, which keeps the stored password.
function terminusInput(form: ConnectionForm, password: string | null): Record<string, unknown> {
  return {
    kind: 'terminusdb',
    base_url: clean(form.base_url),
    // Blank means the defaults, not a team or database literally named "".
    organization: blank(form.organization) ? null : clean(form.organization),
    database: blank(form.database) ? null : clean(form.database),
    user: clean(form.username),
    password,
  };
}

// Shared by add and edit so the two cannot drift; with no secret, they send
// the same payload.
function datomicInput(form: ConnectionForm): Record<string, unknown> {
  return {
    kind: 'datomic',
    base_url: clean(form.base_url),
    storage: clean(form.storage),
    database: blank(form.database) ? null : clean(form.database),
  };
}

// The service-account JSON to send, or `null`. On add `null` means the
// emulator; on edit it means "keep the stored credential" unless `use_emulator`
// is also set, which is why the two are always sent together there.
function firestoreCredential(form: ConnectionForm): string | null {
  if (form.use_emulator || blank(form.service_account)) return null;
  return form.service_account;
}

// The `kind` object the `update_connection` command expects (a KindEditInput).
// Secret fields are sent verbatim: the backend treats a blank string as "keep
// the stored secret", so we never need to omit them.
export function buildKindEditInput(form: ConnectionForm): Record<string, unknown> {
  switch (form.kind) {
    case 'turso':
      return { kind: 'turso', path: clean(form.path) };
    // Blank is "keep the stored token", as it is for the D1 token above. The
    // URL is not a secret, so it is always sent — that is what makes moving a
    // connection to a new endpoint possible without retyping the credential.
    case 'turso_remote':
      return { kind: 'turso_remote', url: clean(form.url), token: form.token };
    case 'd1':
      return {
        kind: 'd1',
        account_id: clean(form.account_id),
        database_id: clean(form.database_id),
        base_url: blank(form.base_url) ? null : clean(form.base_url),
        token: form.token,
      };
    case 'firestore':
      return {
        kind: 'firestore',
        project_id: clean(form.project_id),
        database_id: blank(form.database_id) ? null : clean(form.database_id),
        base_url: blank(form.base_url) ? null : clean(form.base_url),
        use_emulator: form.use_emulator,
        service_account: firestoreCredential(form),
      };
    case 'mongodb':
      return {
        kind: 'mongodb',
        // Blank is "keep the stored URI", as it is for the D1 token. There is
        // no emulator-style third state: a MongoDB connection always has one.
        uri: blank(form.uri) ? null : clean(form.uri),
        database: blank(form.database) ? null : clean(form.database),
      };
    case 'aurora_dsql_iam':
      return {
        kind: 'aurora_dsql_iam',
        endpoint: form.endpoint,
        region: form.region,
        database: form.database,
        username: form.username,
        // The whole point of the edit form: the id can be rotated on its own,
        // because a blank secret box keeps the key already in the keychain.
        access_key_id: form.access_key_id,
        secret_access_key: blank(form.secret_access_key) ? null : form.secret_access_key,
      };
    // Blank is "keep the stored URL", as it is for every other secret.
    case 'redis':
    case 'valkey':
    case 'memorydb':
    case 'elasticache':
    case 'upstash':
      return redisInput(form, blank(form.url) ? null : clean(form.url));
    case 'terminusdb':
      return terminusInput(form, blank(form.password) ? null : form.password);
    case 'datomic':
      return datomicInput(form);
    case 'postgres':
    case 'mysql':
    case 'dolt':
    case 'neon':
    case 'supabase':
    case 'aurora_dsql':
      return { kind: form.kind, url: dsnFor(form) };
  }
}
