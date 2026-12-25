//! Every word list and pattern the checker uses, in one place.
//!
//! This file necessarily contains German words, because it searches for them; `allow.txt`
//! exempts it from that rule.

/// Folders at the top of the tree that are never published: what a build makes, and the
/// history of git.
pub const UNPUBLISHED_TOP_FOLDERS: &[&str] = &["target", ".git"];

/// Locations whose German text is wanted: files that hold only the German user texts of
/// the application. Their values are not checked; their comments are.
pub const GERMAN_FILES: &[&str] = &[
    "crates/*/locales/de.toml",
    "crates/*/locales/*.de.toml",
    "crates/*/texts/*.de.json",
];

/// Locations that hold user texts in English and German side by side. In them, German is
/// wanted in `de` values only: TOML lines `de = "..."` (also multi-line) and JSON lines
/// `"de": "..."`.
pub const BILINGUAL_FILES: &[&str] = &[
    "crates/easylabs-learn/content/**/*.toml",
    "crates/easylabs-std/templates/*/template.json",
    "crates/easylabs-components/catalog/components.json",
];

/// File endings that are never published: model weights, datasets, archives, binaries,
/// key files.
pub const FORBIDDEN_ENDINGS: &[&str] = &[
    ".safetensors",
    ".gguf",
    ".ggml",
    ".onnx",
    ".pt",
    ".pth",
    ".ckpt",
    ".h5",
    ".tflite",
    ".parquet",
    ".arrow",
    ".npy",
    ".npz",
    ".pkl",
    ".pickle",
    ".zip",
    ".7z",
    ".rar",
    ".tar",
    ".gz",
    ".tgz",
    ".xz",
    ".bz2",
    ".zst",
    ".whl",
    ".exe",
    ".dll",
    ".pdb",
    ".so",
    ".dylib",
    ".msi",
    ".obj",
    ".o",
    ".lib",
    ".a",
    ".pem",
    ".key",
    ".pfx",
    ".p12",
    ".lnk",
    ".log",
    // Leftovers of failed picture comparisons and of editors.
    ".new.png",
    ".diff.png",
    ".old.png",
    ".orig",
    ".rej",
    ".bak",
    ".tmp",
    ".swp",
    ".swo",
    "~",
];

/// File names that are never published.
pub const FORBIDDEN_NAMES: &[&str] = &[
    ".DS_Store",
    "Thumbs.db",
    "desktop.ini",
    ".env",
    "id_rsa",
    "id_ed25519",
    "credentials.json",
];

/// Folder names that are never published.
pub const FORBIDDEN_FOLDERS: &[&str] = &[".vscode", ".idea", "__pycache__", "node_modules"];

/// `.bin` files may hold model weights; above this size they are refused.
pub const BIN_LIMIT: u64 = 64 * 1024;

/// Any file above this size is refused unless it is a known asset.
pub const SIZE_LIMIT: u64 = 512 * 1024;

/// Known assets may be larger, up to this size.
pub const ASSET_SIZE_LIMIT: u64 = 2 * 1024 * 1024;

/// Known assets: third-party files that are shipped on purpose.
pub const KNOWN_ASSETS: &[&str] = &["assets/**/*.ttf", "assets/**/*.otf"];

/// Files that must be listed in THIRD-PARTY-NOTICES.md (by their folder or their name).
pub const NOTICE_NEEDED: &[&str] = &[
    "**/*.ttf",
    "**/*.otf",
    "**/*.woff",
    "**/*.woff2",
    "assets/**/*.png",
    "assets/**/*.jpg",
    "assets/**/*.svg",
    "assets/**/*.ico",
    "assets/**/*.wav",
    "assets/**/*.ogg",
];

/// File names that are licence texts.
pub const LICENCE_FILE_PREFIXES: &[&str] = &["LICENSE", "LICENCE", "COPYING", "OFL", "NOTICE"];

/// Values of the environment that are too common to be a trace of one person.
pub const GENERIC_PERSONAL_VALUES: &[&str] = &[
    "root",
    "runner",
    "user",
    "users",
    "admin",
    "administrator",
    "vagrant",
    "builder",
    "ubuntu",
    "localhost",
    "default",
    "public",
    "home",
    "system",
];

/// User names in example paths that are placeholders, not people.
pub const PLACEHOLDER_USERS: &[&str] = &[
    "user",
    "username",
    "<user>",
    "<name>",
    "name",
    "you",
    "me",
    "someone",
    "example",
    "alice",
    "bob",
    "runner",
    "public",
    "default",
    "test",
    "tester",
    "jane",
    "john",
    "x",
    "$user",
    "%username%",
    "{user}",
    "<you>",
];

/// E-mail domains that are neutral.
pub const NEUTRAL_EMAIL_DOMAINS: &[&str] = &[
    "example.com",
    "example.org",
    "example.net",
    "example",
    "localhost",
    "invalid",
    "test",
    "users.noreply.github.com",
];

/// Local paths: a drive or Unix home folder that names a person.
pub const LOCAL_PATH_PATTERNS: &[&str] = &[
    r"(?i)\b[a-z]:(?:\\\\|\\|/)+(?:users|documents and settings)(?:\\\\|\\|/)+([^\\/\s'`<>|*?]+)",
    r"(?i)(?:^|[\s'`(=])/[a-z]/users/([^/\s'`]+)",
    r"(?:^|[\s'`(=:])/home/([a-z_][a-z0-9_.-]*)",
    r"(?:^|[\s'`(=:])/Users/([A-Za-z_][A-Za-z0-9_.-]*)",
];

/// An e-mail address.
pub const EMAIL_PATTERN: &str =
    r"[A-Za-z0-9._%+-]+@([A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,})\b";

/// Secrets: tokens, keys, client ids and private key headers.
pub const SECRET_PATTERNS: &[(&str, &str)] = &[
    (
        "private key",
        r"-{5}BEGIN (?:RSA |EC |DSA |OPENSSH |ENCRYPTED |PGP )?PRIVATE KEY(?: BLOCK)?-{5}",
    ),
    (
        "GitHub token",
        r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{36}\b|\bgithub_pat_[A-Za-z0-9_]{40,}",
    ),
    ("API key", r"\bsk-(?:ant-|proj-)?[A-Za-z0-9_-]{20,}"),
    ("Hugging Face token", r"\bhf_[A-Za-z0-9]{30,}\b"),
    ("AWS key", r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
    ("Google API key", r"\bAIza[0-9A-Za-z_-]{35}\b"),
    (
        "Google OAuth client",
        r"\b[0-9]{6,}-[a-z0-9]{20,}\.apps\.googleusercontent\.com\b|\bGOCSPX[-][A-Za-z0-9_-]{10,}",
    ),
    (
        "Google access or refresh token",
        r"\bya29\.[A-Za-z0-9_-]{10,}|\b1//0[A-Za-z0-9_-]{10,}",
    ),
    ("Slack token", r"\bxox[abprs]-[A-Za-z0-9-]{10,}"),
    ("bearer token", r"(?i)\bbearer\s+[A-Za-z0-9_\-.=]{30,}"),
    (
        "assigned secret",
        r#"(?i)\b(?:api[_-]?key|secret|client[_-]?secret|access[_-]?token|auth[_-]?token|password|passwd)\b["']?\s*[:=]\s*["'][A-Za-z0-9_\-+/=.]{16,}["']"#,
    ),
];

/// A copyright line. Lines that do not name the EasyLabs authors are reported.
pub const COPYRIGHT_PATTERN: &str = r"(?i)\bcopyright\b\s*(?:\(c\)|©)?\s*(?:[0-9]{4})";

/// Characters nobody sees: control characters except the tab, marks of the writing direction,
/// characters without a width, fillers, variation selectors and tags.
pub const HIDDEN_PATTERN: &str = r"[\x00-\x08\x0B-\x1F\x7F-\x9F\xAD\u{61C}\u{115F}\u{1160}\u{180E}\u{200B}-\u{200F}\u{2028}-\u{202E}\u{2060}-\u{206F}\u{3164}\u{FE00}-\u{FE0F}\u{FEFF}\u{FFA0}\u{FFF9}-\u{FFFC}\u{E0000}-\u{E01EF}]";

/// A Cyrillic letter right beside a Latin one, which it often looks like. The letter of an
/// escape such as `\n` is no neighbour.
pub const LOOK_ALIKE_PATTERN: &str =
    r"(?:^|[^\\])[A-Za-z][\u{400}-\u{52F}]|[\u{400}-\u{52F}][A-Za-z]";

/// German letters.
pub const GERMAN_LETTERS: &[char] = &['ä', 'ö', 'ü', 'Ä', 'Ö', 'Ü', 'ß'];

/// German words that are not English words: one of them is enough. Matched as whole words,
/// ignoring case.
pub const GERMAN_STRONG_WORDS: &[&str] = &[
    "nicht",
    "und",
    "für",
    "fuer",
    "wird",
    "werden",
    "wurde",
    "oder",
    "dass",
    "über",
    "ueber",
    "keine",
    "kein",
    "auch",
    "noch",
    "sind",
    "eine",
    "einen",
    "einem",
    "einer",
    "eines",
    "wenn",
    "weil",
    "aber",
    "jetzt",
    "muss",
    "soll",
    "kann",
    "können",
    "diese",
    "dieser",
    "dieses",
    "zum",
    "zur",
    "beim",
    "ohne",
    "zwischen",
    "datei",
    "dateien",
    "fehler",
    "bericht",
    "berichte",
    "deckel",
    "aufgabe",
    "ordner",
    "pfad",
    "einstellungen",
    "beispiel",
    "modell",
    "gewichte",
    "schritt",
    "vorlage",
    "benutzer",
    "prüfung",
    "hinweis",
    "fenster",
    "knoten",
    "bereich",
    "zeile",
    "läuft",
    "lauf",
    "läufe",
    "noch",
    "schon",
    "alle",
    "gibt",
    "nach",
    "wir",
    "ich",
    "sich",
    "hier",
    "nur",
    "bei",
    "vom",
    "durch",
    "fehlt",
    "gesetzt",
    "liefen",
];

/// German stems that mark a file or folder name as German.
pub const GERMAN_NAME_STEMS: &[&str] = &[
    "beispiel",
    "plattform",
    "architektur",
    "algorithmen",
    "lauf",
    "projekt",
    "einstellung",
    "vorlage",
    "gewicht",
    "bericht",
    "letzte",
    "daten",
    "deckel",
    "schritt",
    "modell",
    "lektion",
    "aufgabe",
    "pruefung",
    "prüfung",
    "ergebnis",
    "ausgabe",
    "eingabe",
];
