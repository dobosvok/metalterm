//! Allocation-free inline completions for commands with stable, finite vocabularies.
//!
//! This is deliberately a tiny provider seam, not a shell parser. The line editor stays
//! authoritative; a provider may only extend the command-path token currently at the caret.
//! Dynamic filesystem and shell completions belong in an asynchronous provider, never in
//! the renderer or PTY pump.

struct CommandSpec {
    command: &'static str,
    candidates: &'static [&'static str],
    nested: &'static [NestedSpec],
}

/// Children of one complete top-level subcommand.
///
/// Candidate words are packed into one static string. Nested vocabularies are only read
/// after a third token exists, and this avoids a 16-byte fat pointer per word in the
/// resident `__DATA_CONST` segment while keeping the lookup allocation-free.
struct NestedSpec {
    parent: &'static str,
    candidates: &'static str,
}

// Ranked for inline use rather than alphabetically. For the ambiguous `git st`, status is
// the least surprising default and matches the command users most often intend there.
const GIT_SUBCOMMANDS: &[&str] = &[
    "status",
    "stash",
    "stage",
    "switch",
    "show",
    "shortlog",
    "submodule",
    "add",
    "branch",
    "checkout",
    "cherry-pick",
    "clone",
    "commit",
    "diff",
    "fetch",
    "init",
    "log",
    "merge",
    "mv",
    "pull",
    "push",
    "rebase",
    "remote",
    "reset",
    "restore",
    "revert",
    "rm",
    "show-branch",
    "tag",
    "worktree",
];

const BREW_SUBCOMMANDS: &[&str] = &[
    "install",
    "info",
    "list",
    "search",
    "update",
    "upgrade",
    "outdated",
    "services",
    "bundle",
    "doctor",
    "cleanup",
    "config",
    "deps",
    "desc",
    "fetch",
    "formulae",
    "leaves",
    "link",
    "livecheck",
    "tap",
    "uninstall",
    "unlink",
    "uses",
];

const DOCKER_SUBCOMMANDS: &[&str] = &[
    "compose",
    "container",
    "context",
    "run",
    "build",
    "ps",
    "images",
    "exec",
    "logs",
    "inspect",
    "pull",
    "push",
    "start",
    "stats",
    "stop",
    "restart",
    "attach",
    "builder",
    "buildx",
    "commit",
    "cp",
    "create",
    "debug",
    "desktop",
    "diff",
    "events",
    "export",
    "history",
    "image",
    "import",
    "info",
    "init",
    "load",
    "login",
    "logout",
    "manifest",
    "network",
    "pause",
    "port",
    "rename",
    "rm",
    "rmi",
    "save",
    "search",
    "service",
    "stack",
    "swarm",
    "system",
    "tag",
    "top",
    "unpause",
    "update",
    "version",
    "volume",
    "wait",
];

const NPM_SUBCOMMANDS: &[&str] = &[
    "install",
    "init",
    "run",
    "test",
    "exec",
    "start",
    "publish",
    "update",
    "outdated",
    "audit",
    "bugs",
    "cache",
    "ci",
    "completion",
    "config",
    "create",
    "dedupe",
    "diff",
    "dist-tag",
    "docs",
    "doctor",
    "explain",
    "explore",
    "fund",
    "help",
    "link",
    "login",
    "logout",
    "org",
    "owner",
    "pack",
    "ping",
    "pkg",
    "prefix",
    "profile",
    "query",
    "prune",
    "rebuild",
    "repo",
    "restart",
    "root",
    "sbom",
    "search",
    "set",
    "shrinkwrap",
    "star",
    "stars",
    "stop",
    "team",
    "token",
    "trust",
    "uninstall",
    "unpublish",
    "version",
    "view",
    "whoami",
];

const GH_SUBCOMMANDS: &[&str] = &[
    "pr",
    "repo",
    "issue",
    "run",
    "workflow",
    "auth",
    "release",
    "api",
    "attestation",
    "browse",
    "cache",
    "codespace",
    "copilot",
    "completion",
    "config",
    "extension",
    "gist",
    "label",
    "org",
    "project",
    "ruleset",
    "search",
    "secret",
    "ssh-key",
    "status",
    "variable",
];

const CARGO_SUBCOMMANDS: &[&str] = &[
    "build",
    "check",
    "test",
    "run",
    "clippy",
    "clean",
    "fmt",
    "add",
    "update",
    "bench",
    "doc",
    "fetch",
    "fix",
    "generate-lockfile",
    "help",
    "install",
    "init",
    "info",
    "locate-project",
    "login",
    "metadata",
    "new",
    "owner",
    "package",
    "publish",
    "remove",
    "report",
    "search",
    "tree",
    "uninstall",
    "vendor",
    "version",
    "yank",
];

const KUBECTL_SUBCOMMANDS: &[&str] = &[
    "get",
    "describe",
    "logs",
    "apply",
    "exec",
    "rollout",
    "config",
    "port-forward",
    "api-resources",
    "api-versions",
    "auth",
    "autoscale",
    "certificate",
    "cluster-info",
    "completion",
    "cordon",
    "cp",
    "create",
    "delete",
    "diff",
    "drain",
    "edit",
    "explain",
    "expose",
    "kustomize",
    "label",
    "options",
    "patch",
    "plugin",
    "proxy",
    "replace",
    "run",
    "scale",
    "set",
    "taint",
    "top",
    "version",
    "wait",
];

const UV_SUBCOMMANDS: &[&str] = &[
    "run", "add", "sync", "lock", "pip", "venv", "python", "tool", "init", "build", "publish",
    "version", "cache", "export", "format", "help", "self", "tree",
];

const TERRAFORM_SUBCOMMANDS: &[&str] = &[
    "init",
    "plan",
    "apply",
    "validate",
    "fmt",
    "output",
    "workspace",
    "console",
    "force-unlock",
    "get",
    "graph",
    "import",
    "login",
    "logout",
    "metadata",
    "providers",
    "show",
    "state",
    "test",
    "version",
    "destroy",
];

const GIT_NESTED: &[NestedSpec] = &[
    NestedSpec {
        parent: "worktree",
        candidates: "list add remove prune move repair lock unlock",
    },
    NestedSpec {
        parent: "stash",
        candidates: "list push pop show apply branch drop clear create store export import save",
    },
    NestedSpec {
        parent: "remote",
        candidates: "add show update get-url set-url rename remove prune set-head set-branches",
    },
    NestedSpec {
        parent: "submodule",
        candidates: "update status init add deinit summary foreach sync set-branch set-url absorbgitdirs",
    },
];

const BREW_NESTED: &[NestedSpec] = &[
    NestedSpec {
        parent: "services",
        candidates: "list start stop restart info run kill cleanup",
    },
    NestedSpec {
        parent: "bundle",
        candidates: "install dump cleanup check list exec add edit env remove sh",
    },
];

const DOCKER_NESTED: &[NestedSpec] = &[
    NestedSpec {
        parent: "compose",
        candidates: "up down build ps logs exec run pull push start stop restart config create attach bridge commit convert cp events export images kill ls pause port publish rm scale stats top unpause version",
    },
    NestedSpec {
        parent: "container",
        candidates: "ls run create start stop restart rm exec logs inspect stats top attach commit cp diff export kill pause port prune rename unpause update wait",
    },
    NestedSpec {
        parent: "image",
        candidates: "ls build pull push inspect rm prune history import load save tag",
    },
    NestedSpec {
        parent: "network",
        candidates: "ls create connect disconnect inspect prune rm",
    },
    NestedSpec {
        parent: "volume",
        candidates: "ls create inspect prune rm update",
    },
    NestedSpec {
        parent: "system",
        candidates: "df events info prune",
    },
    NestedSpec {
        parent: "builder",
        candidates: "build prune",
    },
];

const NPM_NESTED: &[NestedSpec] = &[
    NestedSpec {
        parent: "config",
        candidates: "get set delete list edit fix",
    },
    NestedSpec {
        parent: "cache",
        candidates: "add clean ls verify npx",
    },
    NestedSpec {
        parent: "owner",
        candidates: "add rm ls",
    },
    NestedSpec {
        parent: "team",
        candidates: "create destroy add rm ls",
    },
    NestedSpec {
        parent: "token",
        candidates: "create revoke list",
    },
    NestedSpec {
        parent: "pkg",
        candidates: "delete get set",
    },
    NestedSpec {
        parent: "dist-tag",
        candidates: "add rm ls",
    },
    NestedSpec {
        parent: "profile",
        candidates: "get set enable-2fa disable-2fa",
    },
];

const GH_NESTED: &[NestedSpec] = &[
    NestedSpec {
        parent: "pr",
        candidates: "checkout checks create list status view close comment diff edit lock merge ready reopen revert review unlock update-branch",
    },
    NestedSpec {
        parent: "repo",
        candidates: "clone create list view fork delete rename archive autolink deploy-key edit gitignore license read-dir read-file set-default sync unarchive",
    },
    NestedSpec {
        parent: "issue",
        candidates: "create list status view close comment delete develop edit lock pin reopen transfer unlock unpin",
    },
    NestedSpec {
        parent: "run",
        candidates: "list view watch rerun cancel delete download",
    },
    NestedSpec {
        parent: "workflow",
        candidates: "list view run enable disable",
    },
    NestedSpec {
        parent: "release",
        candidates: "create list view download delete edit upload verify verify-asset",
    },
    NestedSpec {
        parent: "auth",
        candidates: "login logout status refresh setup-git switch token",
    },
];

const CARGO_NESTED: &[NestedSpec] = &[NestedSpec {
    parent: "report",
    candidates: "future-incompatibilities",
}];

const KUBECTL_NESTED: &[NestedSpec] = &[
    NestedSpec {
        parent: "config",
        candidates: "get-contexts current-context use-context set-context rename-context delete-context get-clusters delete-cluster get-users delete-user set-cluster set-credentials set unset view",
    },
    NestedSpec {
        parent: "rollout",
        candidates: "status restart history undo pause resume",
    },
    NestedSpec {
        parent: "auth",
        candidates: "can-i reconcile",
    },
    NestedSpec {
        parent: "certificate",
        candidates: "approve deny",
    },
    NestedSpec {
        parent: "cluster-info",
        candidates: "dump",
    },
    NestedSpec {
        parent: "create",
        candidates: "deployment service configmap secret namespace job cronjob token serviceaccount role rolebinding clusterrole clusterrolebinding quota priorityclass poddisruptionbudget",
    },
    NestedSpec {
        parent: "set",
        candidates: "image env resources selector serviceaccount subject",
    },
    NestedSpec {
        parent: "top",
        candidates: "pod node",
    },
];

const UV_NESTED: &[NestedSpec] = &[
    NestedSpec {
        parent: "pip",
        candidates: "install uninstall compile sync freeze list show tree check",
    },
    NestedSpec {
        parent: "tool",
        candidates: "run install upgrade list uninstall update-shell dir",
    },
    NestedSpec {
        parent: "python",
        candidates: "list install upgrade find pin dir uninstall update-shell",
    },
    NestedSpec {
        parent: "cache",
        candidates: "clean prune dir size",
    },
    NestedSpec {
        parent: "self",
        candidates: "update",
    },
];

const TERRAFORM_NESTED: &[NestedSpec] = &[
    NestedSpec {
        parent: "workspace",
        candidates: "list show select new delete",
    },
    NestedSpec {
        parent: "state",
        candidates: "list show mv rm pull push replace-provider",
    },
    NestedSpec {
        parent: "providers",
        candidates: "lock mirror schema",
    },
];

const SPECS: &[CommandSpec] = &[
    CommandSpec {
        command: "git",
        candidates: GIT_SUBCOMMANDS,
        nested: GIT_NESTED,
    },
    CommandSpec {
        command: "brew",
        candidates: BREW_SUBCOMMANDS,
        nested: BREW_NESTED,
    },
    CommandSpec {
        command: "docker",
        candidates: DOCKER_SUBCOMMANDS,
        nested: DOCKER_NESTED,
    },
    CommandSpec {
        command: "npm",
        candidates: NPM_SUBCOMMANDS,
        nested: NPM_NESTED,
    },
    CommandSpec {
        command: "gh",
        candidates: GH_SUBCOMMANDS,
        nested: GH_NESTED,
    },
    CommandSpec {
        command: "cargo",
        candidates: CARGO_SUBCOMMANDS,
        nested: CARGO_NESTED,
    },
    CommandSpec {
        command: "kubectl",
        candidates: KUBECTL_SUBCOMMANDS,
        nested: KUBECTL_NESTED,
    },
    CommandSpec {
        command: "uv",
        candidates: UV_SUBCOMMANDS,
        nested: UV_NESTED,
    },
    CommandSpec {
        command: "terraform",
        candidates: TERRAFORM_SUBCOMMANDS,
        nested: TERRAFORM_NESTED,
    },
    CommandSpec {
        command: "tofu",
        candidates: TERRAFORM_SUBCOMMANDS,
        nested: TERRAFORM_NESTED,
    },
];

/// Returns the static suffix to display after `cursor`, if a native spec can complete it.
///
/// The hot path performs no allocation, I/O, process launch or locking. It is called only
/// when the shell reports a changed edit-line revision, not once per rendered frame.
pub fn inline_suffix(text: &str, cursor: usize) -> Option<&'static str> {
    if cursor != text.chars().count() || text.ends_with(char::is_whitespace) {
        return None;
    }

    let mut words = text.split_ascii_whitespace();
    let command = words.next()?;
    let parent_or_prefix = words.next()?;
    let nested_prefix = words.next();
    if words.next().is_some() {
        return None;
    }
    let spec = SPECS.iter().find(|spec| spec.command == command)?;
    if let Some(prefix) = nested_prefix {
        if !valid_prefix(prefix) {
            return None;
        }
        let nested = spec
            .nested
            .iter()
            .find(|nested| nested.parent == parent_or_prefix)?;
        return resolve_suffix(prefix, nested.candidates.split_ascii_whitespace());
    }

    let prefix = parent_or_prefix;
    if !valid_prefix(prefix) {
        return None;
    }
    // `co` is both highly ambiguous (`codespace`, `copilot`, `completion`, `config`) and
    // the conventional user-defined alias for `gh pr checkout`. Ranking any one of those
    // built-ins from two letters would make the native fallback rewrite a valid command;
    // the documented built-ins remain available from their first unambiguous third letter.
    if matches!((command, prefix), ("gh", "co")) {
        return None;
    }
    resolve_suffix(prefix, spec.candidates.iter().copied())
}

#[inline]
fn valid_prefix(prefix: &str) -> bool {
    prefix.len() >= 2
        && prefix
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// Exact tokens win over longer words, regardless of ranking. `gh pr`, for example, must
/// not become `gh project`; the same invariant applies at every nested level.
#[inline]
fn resolve_suffix(
    prefix: &str,
    candidates: impl Iterator<Item = &'static str>,
) -> Option<&'static str> {
    let mut ranked = None;
    for candidate in candidates {
        if candidate == prefix {
            return None;
        }
        if ranked.is_none()
            && let Some(suffix) = candidate.strip_prefix(prefix)
            && prefix.len() >= minimum_inline_prefix(candidate)
        {
            ranked = Some(suffix);
        }
    }
    ranked
}

/// Ambiguous aliases and commands that disable, remove, or replace resources require a
/// deliberate prefix. They remain available inline without appearing from a vague stem.
fn minimum_inline_prefix(candidate: &str) -> usize {
    if candidate.starts_with("delete-")
        || candidate.starts_with("disable-")
        || candidate.starts_with("replace-")
        || matches!(
            candidate,
            "clean"
                | "cleanup"
                | "clear"
                | "delete"
                | "destroy"
                | "drain"
                | "drop"
                | "down"
                | "force-unlock"
                | "prune"
                | "remove"
                | "replace"
                | "reset"
                | "rm"
                | "rmi"
                | "revoke"
                | "uninstall"
                | "unpublish"
                | "yank"
        )
    {
        candidate.len().min(4)
    } else {
        2
    }
}

const MAX_SUGGESTION_BYTES: usize = 256;
const MAX_TAB_CANDIDATES: usize = 128;
const MAX_DIR_ENTRIES_SCAN: usize = 512;

const BUILTIN_TAB_COMMANDS: &[&str] = &[
    "cd",
    "clear",
    "cls",
    "cmd",
    "code",
    "copy",
    "cp",
    "del",
    "dir",
    "echo",
    "env",
    "exit",
    "export",
    "help",
    "ls",
    "mkdir",
    "move",
    "mv",
    "powershell",
    "pwd",
    "pwsh",
    "rm",
    "rmdir",
    "set",
    "type",
    "where",
    "which",
    "wsl",
];

fn char_to_byte_index(text: &str, char_idx: usize) -> usize {
    if char_idx == 0 {
        return 0;
    }
    text.char_indices()
        .nth(char_idx)
        .map_or(text.len(), |(idx, _)| idx)
}

/// Returns the newest matching history suffix when the caret sits at end-of-line.
///
/// Mirrors the ZLE rule in `shell_integration.zsh`: empty lines, leading spaces,
/// mid-line carets, and multiline buffers produce no history suggestion.
#[must_use]
pub fn history_suggestion<'a>(
    text: &str,
    cursor: usize,
    history: &'a [String],
) -> Option<&'a str> {
    if text.is_empty()
        || cursor != text.chars().count()
        || text.starts_with(' ')
        || text.contains('\n')
    {
        return None;
    }
    let suffix = history
        .iter()
        .rev()
        .find_map(|entry| (entry.len() > text.len()).then(|| entry.strip_prefix(text)).flatten())?;
    if suffix.len() <= MAX_SUGGESTION_BYTES {
        return Some(suffix);
    }
    let mut end = MAX_SUGGESTION_BYTES;
    while end > 0 && !suffix.is_char_boundary(end) {
        end -= 1;
    }
    (end > 0).then_some(&suffix[..end])
}

/// Extracts the leading whitespace + next word from an autosuggestion suffix.
#[must_use]
pub fn accept_next_word(suffix: &str) -> &str {
    let mut seen_word = false;
    let mut end = suffix.len();
    for (idx, ch) in suffix.char_indices() {
        if ch.is_whitespace() {
            if seen_word {
                end = idx;
                break;
            }
        } else {
            seen_word = true;
        }
    }
    &suffix[..end]
}

/// Returns `(replace_start_char, replace_end_char, candidates)` for `SPECS` subcommands.
#[must_use]
pub fn subcommand_candidates(text: &str, cursor: usize) -> Option<(usize, usize, Vec<String>)> {
    let cursor = cursor.min(text.chars().count());
    let before = &text[..char_to_byte_index(text, cursor)];
    if before.trim_start().is_empty() {
        return None;
    }

    let trailing_space = before.ends_with(char::is_whitespace);
    let (token_start_byte, prefix, prior_slice) = if trailing_space {
        (before.len(), "", before)
    } else {
        let start = before
            .rfind(char::is_whitespace)
            .map_or(0, |idx| idx + before[idx..].chars().next().map_or(1, char::len_utf8));
        (start, &before[start..], &before[..start])
    };

    if !prefix.is_empty() && !prefix.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return None;
    }

    let prior: Vec<&str> = prior_slice.split_ascii_whitespace().collect();
    if prior.is_empty() || prior.len() > 2 {
        return None;
    }

    let cmd_name = prior[0]
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(prior[0])
        .strip_suffix(".exe")
        .or_else(|| {
            prior[0]
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(prior[0])
                .strip_suffix(".EXE")
        })
        .unwrap_or(prior[0]);
    let spec = SPECS
        .iter()
        .find(|spec| spec.command.eq_ignore_ascii_case(cmd_name))?;

    let prefix_lower = prefix.to_ascii_lowercase();
    let mut matches = Vec::new();
    if prior.len() == 1 {
        for &candidate in spec.candidates {
            if candidate.to_ascii_lowercase().starts_with(&prefix_lower) {
                matches.push(candidate.to_owned());
                if matches.len() >= MAX_TAB_CANDIDATES {
                    break;
                }
            }
        }
    } else {
        let nested = spec
            .nested
            .iter()
            .find(|n| n.parent.eq_ignore_ascii_case(prior[1]))?;
        for candidate in nested.candidates.split_ascii_whitespace() {
            if candidate.to_ascii_lowercase().starts_with(&prefix_lower) {
                matches.push(candidate.to_owned());
                if matches.len() >= MAX_TAB_CANDIDATES {
                    break;
                }
            }
        }
    }

    if matches.is_empty() {
        return None;
    }
    let start_char = before[..token_start_byte].chars().count();
    Some((start_char, cursor, matches))
}

fn active_token_span(before: &str) -> (usize, &str, bool, bool) {
    let mut token_start = 0usize;
    let mut in_token = false;
    let mut in_quotes = false;
    let mut word_count = 0usize;

    for (idx, ch) in before.char_indices() {
        if !in_token {
            if ch.is_whitespace() {
                continue;
            }
            in_token = true;
            token_start = idx;
            in_quotes = ch == '"';
            word_count += 1;
        } else if in_quotes {
            if ch == '"' {
                in_quotes = false;
            }
        } else if ch.is_whitespace() {
            in_token = false;
        }
    }

    if !in_token {
        return (before.len(), "", word_count == 0, false);
    }
    let raw = &before[token_start..];
    let has_open_quote = raw.starts_with('"');
    let unquoted = raw.strip_prefix('"').unwrap_or(raw);
    let unquoted = unquoted.strip_suffix('"').unwrap_or(unquoted);
    (token_start, unquoted, word_count == 1, has_open_quote)
}

fn command_candidates(prefix: &str, path_commands: &[String]) -> Vec<String> {
    let prefix_lower = prefix.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut seen_lower = Vec::new();

    let mut push_unique = |cand: &str| {
        if out.len() >= MAX_TAB_CANDIDATES {
            return;
        }
        let lower = cand.to_ascii_lowercase();
        if !lower.starts_with(&prefix_lower) || seen_lower.iter().any(|s| s == &lower) {
            return;
        }
        seen_lower.push(lower);
        out.push(cand.to_owned());
    };

    for spec in SPECS {
        push_unique(spec.command);
    }
    for &cmd in BUILTIN_TAB_COMMANDS {
        push_unique(cmd);
    }
    for cmd in path_commands {
        push_unique(cmd);
    }

    out.sort_by_key(|c| c.to_ascii_lowercase());
    out
}

fn normalize_local_dir(raw: &str) -> Option<std::path::PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let normalized = if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
        &trimmed[1..]
    } else {
        trimmed
    };
    let path = std::path::PathBuf::from(normalized);
    path.is_dir().then_some(path)
}

fn home_dir_path() -> Option<std::path::PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
}

fn fs_path_candidates(
    token: &str,
    had_open_quote: bool,
    cwd: Option<&str>,
) -> Vec<String> {
    let base_cwd = cwd
        .and_then(normalize_local_dir)
        .or_else(|| std::env::current_dir().ok());

    let (dir_prefix, leaf_prefix) = match token.rfind(['/', '\\']) {
        Some(sep_idx) => (&token[..=sep_idx], &token[sep_idx + 1..]),
        None => ("", token),
    };

    let search_dir = if dir_prefix.is_empty() {
        if token == "~"
            && let Some(home) = home_dir_path()
        {
            let sep = if cfg!(windows) { '\\' } else { '/' };
            let _ = home;
            return vec![format!("~{sep}")];
        }
        base_cwd
    } else if dir_prefix == "~/" || dir_prefix == "~\\" {
        home_dir_path()
    } else if let Some(rest) = dir_prefix
        .strip_prefix("~/")
        .or_else(|| dir_prefix.strip_prefix("~\\"))
    {
        home_dir_path().map(|home| home.join(rest))
    } else {
        let p = std::path::Path::new(dir_prefix);
        if p.is_absolute() {
            Some(p.to_path_buf())
        } else {
            base_cwd.map(|base| base.join(p))
        }
    };

    let Some(dir) = search_dir else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };

    let default_sep = if dir_prefix.contains('/') {
        '/'
    } else if cfg!(windows) || dir_prefix.contains('\\') {
        '\\'
    } else {
        '/'
    };
    let leaf_lower = leaf_prefix.to_ascii_lowercase();
    let show_hidden = leaf_prefix.starts_with('.');

    let mut items: Vec<(bool, String, String)> = Vec::new();
    for entry in entries.take(MAX_DIR_ENTRIES_SCAN).flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if !lower.starts_with(&leaf_lower) {
            continue;
        }
        let is_dir = entry.file_type().is_ok_and(|ft| ft.is_dir());
        let mut combined = String::with_capacity(dir_prefix.len() + name.len() + 3);
        combined.push_str(dir_prefix);
        combined.push_str(&name);
        if is_dir {
            combined.push(default_sep);
        }
        let needs_quote = had_open_quote || combined.chars().any(char::is_whitespace);
        let formatted = if needs_quote {
            format!("\"{combined}\"")
        } else {
            combined
        };
        items.push((!is_dir, lower, formatted));
        if items.len() >= MAX_TAB_CANDIDATES {
            break;
        }
    }

    items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    items.into_iter().map(|(_, _, s)| s).collect()
}

/// Computes `Tab` completion replacement span and candidates for an edit-line buffer.
///
/// Order mirrors shell completion: known CLI subcommands first, command names when
/// completing the first word, then working-directory / explicit filesystem paths.
#[must_use]
pub fn tab_complete_candidates(
    text: &str,
    cursor: usize,
    cwd: Option<&str>,
    path_commands: &[String],
) -> Option<(usize, usize, Vec<String>)> {
    let cursor = cursor.min(text.chars().count());
    if text[..char_to_byte_index(text, cursor)].trim_start().is_empty() {
        return None;
    }
    if let Some(sub) = subcommand_candidates(text, cursor) {
        return Some(sub);
    }

    let before = &text[..char_to_byte_index(text, cursor)];
    let (token_start_byte, token, is_first_token, had_open_quote) = active_token_span(before);
    let start_char = before[..token_start_byte].chars().count();

    if is_first_token
        && !had_open_quote
        && !token.is_empty()
        && !token.starts_with('.')
        && !token.contains(['/', '\\', ':'])
    {
        let cmds = command_candidates(token, path_commands);
        if !cmds.is_empty() {
            return Some((start_char, cursor, cmds));
        }
    }

    let paths = fs_path_candidates(token, had_open_quote, cwd);
    (!paths.is_empty()).then_some((start_char, cursor, paths))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_status_does_not_depend_on_shell_history() {
        assert_eq!(inline_suffix("git st", 6), Some("atus"));
    }

    #[test]
    fn a_complete_or_extended_command_is_left_alone() {
        assert_eq!(inline_suffix("git status", 10), None);
        assert_eq!(inline_suffix("git status --short", 18), None);
        assert_eq!(inline_suffix("git worktree list", 17), None);
        assert_eq!(inline_suffix("git worktree list extra", 23), None);
        assert_eq!(inline_suffix("git st ", 7), None);
    }

    #[test]
    fn a_short_complete_command_or_reserved_alias_prefix_is_not_extended() {
        for text in [
            "brew info",
            "npm init",
            "gh pr",
            "gh co",
            "cargo init",
            "docker ps",
            "kubectl get",
            "uv pip",
        ] {
            assert_eq!(inline_suffix(text, text.chars().count()), None, "{text}");
        }
    }

    #[test]
    fn only_the_command_at_the_end_of_the_buffer_is_completed() {
        assert_eq!(inline_suffix("git st", 5), None);
        assert_eq!(inline_suffix("echo git st", 11), None);
        assert_eq!(inline_suffix("git s", 5), None);
        assert_eq!(inline_suffix("git 'st", 7), None);
    }

    #[test]
    fn ranked_ambiguous_prefixes_are_deterministic() {
        assert_eq!(inline_suffix("git sta", 7), Some("tus"));
        assert_eq!(inline_suffix("git sw", 6), Some("itch"));
    }

    #[test]
    fn tier_one_tools_have_high_value_inline_completions() {
        for (text, suffix) in [
            ("brew in", "stall"),
            ("brew up", "date"),
            ("docker co", "mpose"),
            ("docker st", "art"),
            ("npm in", "stall"),
            ("npm ru", "n"),
            ("gh cod", "espace"),
            ("gh cop", "ilot"),
            ("gh com", "pletion"),
            ("gh con", "fig"),
            ("gh wo", "rkflow"),
            ("cargo cl", "ippy"),
            ("cargo in", "stall"),
            ("kubectl de", "scribe"),
            ("uv sy", "nc"),
            ("terraform pl", "an"),
            ("tofu va", "lidate"),
        ] {
            assert_eq!(
                inline_suffix(text, text.chars().count()),
                Some(suffix),
                "{text}"
            );
        }
    }

    #[test]
    fn tier_one_tools_complete_nested_subcommands() {
        for (text, suffix) in [
            ("git worktree li", "st"),
            ("git stash po", "p"),
            ("brew services re", "start"),
            ("docker compose bu", "ild"),
            ("docker container ins", "pect"),
            ("npm config ge", "t"),
            ("npm profile se", "t"),
            ("npm profile en", "able-2fa"),
            ("npm profile enable-2", "fa"),
            ("gh pr revi", "ew"),
            ("cargo report fu", "ture-incompatibilities"),
            ("kubectl config ge", "t-contexts"),
            ("kubectl rollout re", "start"),
            ("uv pip ins", "tall"),
            ("terraform state li", "st"),
            ("tofu workspace se", "lect"),
        ] {
            assert_eq!(
                inline_suffix(text, text.chars().count()),
                Some(suffix),
                "{text}"
            );
        }
    }

    #[test]
    fn risky_commands_require_a_deliberate_prefix() {
        for text in [
            "npm pru",
            "npm uni",
            "kubectl del",
            "terraform des",
            "tofu des",
            "git worktree rem",
            "docker image pru",
            "npm config del",
            "kubectl config del",
            "terraform workspace del",
            "terraform state rep",
            "npm profile dis",
        ] {
            assert_eq!(inline_suffix(text, text.chars().count()), None, "{text}");
        }
        for (text, suffix) in [
            ("npm prun", "e"),
            ("npm unin", "stall"),
            ("kubectl dele", "te"),
            ("terraform dest", "roy"),
            ("tofu dest", "roy"),
            ("git worktree remo", "ve"),
            ("docker image prun", "e"),
            ("npm config dele", "te"),
            ("kubectl config dele", "te-context"),
            ("terraform workspace dele", "te"),
            ("terraform state repl", "ace-provider"),
            ("npm profile disa", "ble-2fa"),
        ] {
            assert_eq!(
                inline_suffix(text, text.chars().count()),
                Some(suffix),
                "{text}"
            );
        }
    }

    #[test]
    fn command_specs_have_no_duplicate_or_malformed_candidates() {
        for (spec_index, spec) in SPECS.iter().enumerate() {
            assert!(
                !SPECS[..spec_index]
                    .iter()
                    .any(|seen| seen.command == spec.command),
                "duplicate command spec: {}",
                spec.command
            );
            for (candidate_index, candidate) in spec.candidates.iter().enumerate() {
                assert!(candidate.len() >= 2, "too-short candidate: {candidate}");
                assert!(
                    candidate
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'),
                    "malformed candidate: {candidate}"
                );
                assert!(
                    !spec.candidates[..candidate_index].contains(candidate),
                    "duplicate candidate for {}: {candidate}",
                    spec.command
                );
            }
            for (nested_index, nested) in spec.nested.iter().enumerate() {
                assert!(
                    spec.candidates.contains(&nested.parent),
                    "nested parent missing from {}: {}",
                    spec.command,
                    nested.parent
                );
                assert!(
                    !spec.nested[..nested_index]
                        .iter()
                        .any(|seen| seen.parent == nested.parent),
                    "duplicate nested parent for {}: {}",
                    spec.command,
                    nested.parent
                );
                for (candidate_index, candidate) in
                    nested.candidates.split_ascii_whitespace().enumerate()
                {
                    assert!(candidate.len() >= 2, "too-short candidate: {candidate}");
                    assert!(
                        candidate
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'),
                        "malformed nested candidate: {candidate}"
                    );
                    assert!(
                        !nested
                            .candidates
                            .split_ascii_whitespace()
                            .take(candidate_index)
                            .any(|seen| seen == candidate),
                        "duplicate candidate for {} {}: {candidate}",
                        spec.command,
                        nested.parent
                    );
                }
            }
        }
    }

    #[test]
    fn nested_specs_stay_compact_and_bounded() {
        assert_eq!(std::mem::size_of::<NestedSpec>(), 32);
        for spec in SPECS {
            assert!(
                spec.nested.len() <= 8,
                "{} scans too many parent groups: {}",
                spec.command,
                spec.nested.len()
            );
            for nested in spec.nested {
                assert!(
                    nested.candidates.split_ascii_whitespace().count() <= 40,
                    "{} {} scans too many candidates",
                    spec.command,
                    nested.parent
                );
            }
        }
    }

    #[test]
    fn every_returned_suffix_completes_a_declared_candidate() {
        for spec in SPECS {
            for candidate in spec.candidates {
                let complete = format!("{} {candidate}", spec.command);
                assert_eq!(
                    inline_suffix(&complete, complete.chars().count()),
                    None,
                    "a complete command was extended: {complete}"
                );

                for prefix_len in 2..candidate.len() {
                    let prefix = &candidate[..prefix_len];
                    let text = format!("{} {prefix}", spec.command);
                    let Some(suffix) = inline_suffix(&text, text.chars().count()) else {
                        continue;
                    };
                    let resolved = format!("{prefix}{suffix}");
                    assert!(
                        spec.candidates.contains(&resolved.as_str()),
                        "{text} resolved to undeclared candidate {resolved}"
                    );
                    assert!(!suffix.is_empty(), "{text} returned an empty suffix");
                }
            }
            for nested in spec.nested {
                for candidate in nested.candidates.split_ascii_whitespace() {
                    let complete = format!("{} {} {candidate}", spec.command, nested.parent);
                    assert_eq!(
                        inline_suffix(&complete, complete.chars().count()),
                        None,
                        "a complete nested command was extended: {complete}"
                    );

                    for prefix_len in 2..candidate.len() {
                        let prefix = &candidate[..prefix_len];
                        let text = format!("{} {} {prefix}", spec.command, nested.parent);
                        let Some(suffix) = inline_suffix(&text, text.chars().count()) else {
                            continue;
                        };
                        let resolved = format!("{prefix}{suffix}");
                        assert!(
                            nested
                                .candidates
                                .split_ascii_whitespace()
                                .any(|candidate| candidate == resolved),
                            "{text} resolved to undeclared candidate {resolved}"
                        );
                        assert!(!suffix.is_empty(), "{text} returned an empty suffix");
                    }
                }
            }
        }
    }

    #[test]
    fn history_suggestion_matches_newest_entry_only_at_end_of_line() {
        let history = vec![
            "git status".to_owned(),
            "git switch main".to_owned(),
            " cargo test".to_owned(),
        ];
        assert_eq!(history_suggestion("git s", 5, &history), Some("witch main"));
        assert_eq!(history_suggestion("git s", 3, &history), None);
        assert_eq!(history_suggestion("", 0, &history), None);
        assert_eq!(history_suggestion(" c", 2, &history), None);
        assert_eq!(history_suggestion("git switch main", 15, &history), None);
    }

    #[test]
    fn accept_next_word_consumes_leading_space_and_one_word() {
        assert_eq!(accept_next_word(" --short --branch"), " --short");
        assert_eq!(accept_next_word("atus --short"), "atus");
        assert_eq!(accept_next_word("status"), "status");
    }

    #[test]
    fn subcommand_candidates_complete_top_level_and_nested_specs() {
        let (_, _, top) = subcommand_candidates("git st", 6).expect("git st candidates");
        assert!(top.starts_with(&["status".to_owned(), "stash".to_owned()]));

        let (start, end, nested) =
            subcommand_candidates("git worktree ", 13).expect("git worktree nested");
        assert_eq!((start, end), (13, 13));
        assert!(nested.contains(&"list".to_owned()));
        assert!(nested.contains(&"add".to_owned()));
    }

    #[test]
    fn tab_complete_candidates_resolve_commands_and_filesystem_paths() {
        let path_cmds = vec!["rustc".to_owned(), "ripgrep".to_owned()];
        let (s, e, cmds) =
            tab_complete_candidates("ru", 2, None, &path_cmds).expect("path command match");
        assert_eq!((s, e), (0, 2));
        assert_eq!(cmds, vec!["rustc".to_owned()]);

        let temp_root = std::env::temp_dir().join(format!(
            "metalterm_tab_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_root);
        std::fs::create_dir_all(temp_root.join("AlphaDir")).unwrap();
        std::fs::write(temp_root.join("alpha file.txt"), b"x").unwrap();
        let cwd = temp_root.to_string_lossy().into_owned();

        let (ps, pe, paths) =
            tab_complete_candidates("cd al", 5, Some(&cwd), &[]).expect("fs matches");
        assert_eq!((ps, pe), (3, 5));
        let expected_sep = if cfg!(windows) { '\\' } else { '/' };
        assert_eq!(paths[0], format!("AlphaDir{expected_sep}"));
        assert_eq!(paths[1], "\"alpha file.txt\"".to_owned());

        let _ = std::fs::remove_dir_all(&temp_root);
    }
}
