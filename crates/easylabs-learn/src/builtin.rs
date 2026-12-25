//! The content that ships with the crate, embedded when it is built, so that the app needs
//! no download.

/// The name of the glossary file in messages.
pub(crate) const GLOSSARY_SOURCE: &str = "glossary.toml";

/// The glossary.
pub(crate) const GLOSSARY: &str = include_str!("../content/glossary.toml");

/// The built-in lessons in the order they are taken, each as (file name, text).
pub(crate) const LESSONS: [(&str, &str); 6] = [
    (
        "lessons/01-first-model.toml",
        include_str!("../content/lessons/01-first-model.toml"),
    ),
    (
        "lessons/02-loss-curve.toml",
        include_str!("../content/lessons/02-loss-curve.toml"),
    ),
    (
        "lessons/03-compare-runs.toml",
        include_str!("../content/lessons/03-compare-runs.toml"),
    ),
    (
        "lessons/04-insert-a-node.toml",
        include_str!("../content/lessons/04-insert-a-node.toml"),
    ),
    (
        "lessons/05-own-loss.toml",
        include_str!("../content/lessons/05-own-loss.toml"),
    ),
    (
        "lessons/06-your-own-block.toml",
        include_str!("../content/lessons/06-your-own-block.toml"),
    ),
];
