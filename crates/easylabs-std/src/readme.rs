//! The text of the `README.md` a project made from a template gets.

use crate::Template;
use easylabs_ir::Language;

/// The file that tells, in the language of the project, what the template is about.
pub const README_FILE: &str = "README.md";

impl Template {
    /// The text of [`README_FILE`]: title, description, what one learns, what to try next
    /// and where the data comes from, in `language`.
    pub fn readme(&self, language: Language) -> String {
        let (learn, next, data) = match language {
            Language::En => ("What you learn", "What to try next", "The sample data"),
            Language::De => (
                "Was du lernst",
                "Was du als Nächstes probieren kannst",
                "Die Beispieldaten",
            ),
        };
        let list = |items: Vec<&str>| {
            items
                .iter()
                .map(|item| format!("- {item}\n"))
                .collect::<String>()
        };
        format!(
            "# {}\n\n{}\n\n## {learn}\n\n{}\n## {next}\n\n{}\n## {data}\n\n{}\n",
            self.title(language),
            self.description(language),
            list(self.learn(language)),
            list(self.next_steps(language)),
            self.data_origin(language),
        )
    }
}
