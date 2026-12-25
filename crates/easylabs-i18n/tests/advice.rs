//! The advice of the error texts names only steps the program offers, and the names of
//! buttons and places are the ones the window shows.

use easylabs_i18n::Language;
use std::sync::LazyLock;

/// The texts of the program in `language`. The files are large and every text of them is
/// looked up here, so each is read once.
fn texts(language: Language) -> &'static toml::Table {
    static EN: LazyLock<toml::Table> = LazyLock::new(|| read(include_str!("../locales/en.toml")));
    static DE: LazyLock<toml::Table> = LazyLock::new(|| read(include_str!("../locales/de.toml")));
    match language {
        Language::En => &EN,
        Language::De => &DE,
    }
}

/// The table a file of texts holds.
fn read(file: &str) -> toml::Table {
    toml::from_str(file).expect("the texts are TOML")
}

/// The fields of the explanation of `code`, with every placeholder left as it is.
fn explanation(code: &str, language: Language) -> [String; 3] {
    let entry = &texts(language)["error"][code];
    ["what", "why", "fix"].map(|field| {
        entry[field]
            .as_str()
            .unwrap_or_else(|| panic!("{code} has no {field}"))
            .to_owned()
    })
}

#[test]
fn no_text_offers_a_run_without_a_cap() {
    // The caps start nothing on a system they do not support, and no setting changes that.
    for (language, refused, promised) in [
        (Language::En, "starts no run", "You can still run"),
        (
            Language::De,
            "startet EasyLabs keinen Lauf",
            "Du kannst auch",
        ),
    ] {
        let [_, _, fix] = explanation("EL-CAPS-003", language);
        assert!(fix.contains(refused), "{language:?}: {fix}");
        assert!(!fix.contains(promised), "{language:?}: {fix}");
    }
}

#[test]
fn a_file_the_system_refuses_is_not_put_down_to_the_file_system() {
    // New files get their names also where there are no hard links. What is left is a name
    // that is taken, and a system that refuses to write; and, for a file of a run, its size.
    for (language, guard) in [
        (Language::En, "Controlled folder access"),
        (Language::De, "Überwachte Ordnerzugriff"),
    ] {
        for code in ["EL-CORE-008", "EL-WORKER-007"] {
            let [_, why, fix] = explanation(code, language);
            for wrong in ["FAT", "NTFS", "hard link", "harte Link", "harten Link"] {
                assert!(!why.contains(wrong), "{language:?}: {code}: {why}");
                assert!(!fix.contains(wrong), "{language:?}: {code}: {fix}");
            }
        }
        for code in ["EL-CORE-001", "EL-CORE-008"] {
            let [_, why, _] = explanation(code, language);
            assert!(why.contains(guard), "{language:?}: {code}: {why}");
        }
    }
}

#[test]
fn no_advice_sends_anybody_to_another_file_system() {
    // EasyLabs saves on every drive it may write to, also on one without hard links.
    for language in [Language::En, Language::De] {
        let errors = texts(language)["error"]
            .as_table()
            .expect("the errors by code");
        for code in errors.keys() {
            let [_, _, fix] = explanation(code, language);
            for wrong in ["FAT", "NTFS", "ext4", "hard link", "harte Link"] {
                assert!(!fix.contains(wrong), "{language:?}: {code}: {fix}");
            }
        }
    }
}

#[test]
fn a_lower_learning_rate_needs_a_new_run() {
    // A continued run uses the copy of the recipe in its folder, so a learning rate changed
    // afterwards never reaches it.
    for code in ["EL-API-404", "EL-IR-233", "EL-ENGINE-006", "EL-ENGINE-515"] {
        for (language, new_run) in [
            (Language::En, "tart a new run"),
            (Language::De, "tarte einen neuen Lauf"),
        ] {
            let [_, _, fix] = explanation(code, language);
            assert!(fix.contains(new_run), "{code} {language:?}: {fix}");
            for wrong in [
                "resume it",
                "before you continue",
                "continue from an earlier checkpoint",
                "setze ihn",
                "setze von",
                "weitermachst",
            ] {
                assert!(!fix.contains(wrong), "{code} {language:?}: {fix}");
            }
        }
    }
}

#[test]
fn advice_on_the_learning_rate_says_where_it_stands() {
    // The field stands in a part of the recipe that is folded up at first.
    for language in [Language::En, Language::De] {
        let texts = texts(language);
        let fold = texts["train"]["recipe"]["more"]
            .as_str()
            .expect("the folded part has a title");
        let mut advice: Vec<String> = ["EL-API-404", "EL-IR-233", "EL-ENGINE-515"]
            .map(|code| {
                let [_, _, fix] = explanation(code, language);
                fix
            })
            .into();
        for text in [
            &texts["train"]["result"]["advice_rising"],
            &texts["dpo"]["result"]["fewer"],
        ] {
            advice.push(text.as_str().expect("the advice is a text").to_owned());
        }
        for text in advice {
            assert!(text.contains(fold), "{language:?}: {text}");
        }
    }
}

#[test]
fn an_evaluation_without_a_loss_names_every_cause() {
    // `easylabs-worker`, `evaluate.rs`: one code for data without a single example, for a
    // checkpoint that does not match its log, for a model without a loss, and for a mean
    // that is not finite. More data helps only against the first.
    for (language, causes, condition) in [
        (
            Language::En,
            [
                "too short for a single example",
                "log records",
                "gives no loss",
                "not a number",
            ],
            "If the data is too short, more text or a larger share of unseen data",
        ),
        (
            Language::De,
            [
                "zu kurz für ein einziges Beispiel",
                "Protokoll",
                "keinen Verlust",
                "keine Zahl",
            ],
            "Sind die Daten zu kurz, hilft mehr Text oder ein größerer Anteil",
        ),
    ] {
        let [_, why, fix] = explanation("EL-WORKER-012", language);
        for cause in causes {
            assert!(why.contains(cause), "{language:?}: {cause}: {why}");
        }
        assert!(fix.contains(condition), "{language:?}: {fix}");
    }
}

#[test]
fn the_list_of_components_is_looked_for_in_the_library() {
    // The window shows the components in the area Library; its settings do not list them.
    for code in ["EL-COMP-301", "EL-COMP-401", "EL-COMP-402", "EL-COMP-605"] {
        for (language, place, wrong) in [
            (Language::En, "area Library", "settings"),
            (Language::De, "Bereich Bibliothek", "Einstellungen"),
        ] {
            let [_, _, fix] = explanation(code, language);
            assert!(fix.contains(place), "{code} {language:?}: {fix}");
            assert!(!fix.contains(wrong), "{code} {language:?}: {fix}");
        }
    }
}

#[test]
fn a_checkpoint_the_run_does_not_have_may_have_been_deleted() {
    // `easylabs-core`, `spare_checkpoints.rs`: the older ones of a finished run can go to free
    // their space, and the log of the run goes on naming them.
    for code in [
        "EL-CORE-122",
        "EL-CORE-131",
        "EL-CORE-144",
        "EL-WEIGHTS-037",
    ] {
        for (language, deleted, log) in [
            (Language::En, "deleted to free space", " log "),
            (Language::De, "gelöscht, um Platz zu schaffen", "Protokoll"),
        ] {
            let [what, why, _] = explanation(code, language);
            assert!(why.contains(deleted), "{code} {language:?}: {why}");
            assert!(!what.contains(log), "{code} {language:?}: {what}");
        }
    }
}

#[test]
fn what_the_person_decided_may_be_closed_to_reading_as_well_as_to_changes() {
    // `easylabs-core`, `trust_store.rs`: both end in this error.
    for (language, both, wrong) in [
        (Language::En, ["read", "write down"], "may only read"),
        (Language::De, ["lesen", "aufschreiben"], "darf es nur lesen"),
    ] {
        let [what, why, _] = explanation("EL-CORE-033", language);
        for one in both {
            assert!(what.contains(one), "{language:?}: {one}: {what}");
        }
        assert!(!why.contains(wrong), "{language:?}: {why}");
    }
}

#[test]
fn settings_of_another_version_are_not_called_foreign() {
    // The settings of the library are refused for their format version too.
    for (language, version) in [
        (Language::En, "another version of EasyLabs"),
        (Language::De, "einer anderen Version von EasyLabs"),
    ] {
        let [_, why, _] = explanation("EL-GUI-301", language);
        assert!(why.contains(version), "{language:?}: {why}");
    }
}

/// The text `key` of the table `table` of the window, with every placeholder left as it is.
fn window_text(table: &[&str], key: &str, language: Language) -> String {
    let mut at = texts(language);
    for part in table {
        at = at[*part]
            .as_table()
            .unwrap_or_else(|| panic!("{part} is not a table"));
    }
    at[key]
        .as_str()
        .unwrap_or_else(|| panic!("no text {key}"))
        .to_owned()
}

#[test]
fn a_run_stopped_on_request_goes_on_from_its_last_step() {
    // The worker saves a checkpoint of the step it has reached before it says that it was
    // cancelled, unless no step is done yet.
    for (language, pausing, closing) in [
        (
            Language::En,
            "Saves the state after the step it is working on. You can go on from there",
            "saves its state as a checkpoint",
        ),
        (
            Language::De,
            "Speichert den Stand nach dem laufenden Schritt. Du kannst später genau dort",
            "seinen Stand als Checkpoint",
        ),
    ] {
        for (table, key, saves) in [
            (["train", "run"], "pause_note", pausing),
            (["train", "close"], "body_no_checkpoint", closing),
            (["train", "close"], "body_checkpoint", closing),
            (["train", "announce"], "stopped_on_close", closing),
        ] {
            let text = window_text(&table, key, language);
            assert!(text.contains(saves), "{language:?} {key}: {text}");
        }
    }
}

/// Fails unless `text` holds each of `steps`, one after the other.
#[track_caller]
fn assert_in_order(text: &str, steps: &[&str]) {
    let mut rest = text;
    for step in steps {
        let Some((_, after)) = rest.split_once(*step) else {
            panic!("\"{step}\" is not in its place: {text}");
        };
        rest = after;
    }
}

#[test]
fn a_run_stopped_on_another_machine_starts_anew_only_if_it_never_began() {
    // Connecting fetches what the machine still has, and only then the run is continued. If it
    // cannot take that, for example because its files here are damaged, only going on without the
    // machine frees it. A run that never began is not in the list.
    for (language, steps) in [
        (
            Language::En,
            [
                "Fix the cause",
                "connect to the run first",
                "the same error every time, go on without the machine",
                "continue the run",
                "last checkpoint",
                "not in the list",
                "start it again",
            ],
        ),
        (
            Language::De,
            [
                "Behebe die Ursache",
                "verbinde dich zuerst mit dem Lauf",
                "jedes Mal derselbe Fehler, mach ohne die Maschine weiter",
                "Setze den Lauf danach fort",
                "letzten Checkpoint",
                "nicht in der Liste",
                "starte ihn noch einmal",
            ],
        ),
    ] {
        let [_, _, fix] = explanation("EL-REMOTE-053", language);
        assert_in_order(&fix, &steps);
    }
}

#[test]
fn a_run_whose_note_cannot_be_read_is_given_up_last() {
    // `easylabs-core`, `elsewhere.rs`: one code for a file another program holds for a moment, a
    // damaged one, and one of another version. The run may be healthy on its machine.
    for (language, steps) in [
        (
            Language::En,
            [
                "try again",
                "copy of the project",
                "go on without the machine",
            ],
        ),
        (
            Language::De,
            [
                "versuche es noch einmal",
                "Kopie des Projekts",
                "mach ohne die Maschine weiter",
            ],
        ),
    ] {
        let [_, why, fix] = explanation("EL-CORE-189", language);
        assert!(why.contains("remote.json"), "{language:?}: {why}");
        assert_in_order(&fix, &steps);
    }
}

#[test]
fn a_run_is_given_up_when_connecting_does_not_work_any_more() {
    // The machine may be there and answer: nothing else frees a run whose report is gone.
    for (language, reason) in [
        (Language::En, "only if connecting does not work any more"),
        (Language::De, "nur, wenn Verbinden nicht mehr geht"),
    ] {
        let after = window_text(&["train_place", "give_up_question"], "after", language);
        assert!(after.contains(reason), "{language:?}: {after}");
    }
}

#[test]
fn a_run_that_is_given_up_is_not_said_to_compute_when_only_files_are_there() {
    // Its machine may keep files only: the run is over there, or it stopped with an error.
    for (language, claim, steps) in [
        (
            Language::En,
            "may still",
            ["f it is still computing", "it goes on"],
        ),
        (
            Language::De,
            "ielleicht",
            ["alls er", "noch rechnet, rechnet er"],
        ),
    ] {
        for (table, key) in [
            (&["train_place"][..], "given_up"),
            (&["train_place", "give_up_question"][..], "there"),
        ] {
            let text = window_text(table, key, language);
            assert!(!text.contains(claim), "{language:?} {key}: {text}");
            assert_in_order(&text, &steps);
        }
    }
}

/// Why the action `key` of the window cannot run. These texts lie beside the actions.
fn action_reason(key: &str, language: Language) -> String {
    let file = match language {
        Language::En => include_str!("../../easylabs-workbench/locales/actions.en.toml"),
        Language::De => include_str!("../../easylabs-workbench/locales/actions.de.toml"),
    };
    read(file)["action_reason"][key]
        .as_str()
        .unwrap_or_else(|| panic!("no reason {key}"))
        .to_owned()
}

#[test]
fn a_run_on_another_machine_is_named_where_no_run_can_be_resumed() {
    // Such a run may have stopped with a checkpoint. It goes on only after connecting to it.
    for (language, steps) in [
        (
            Language::En,
            ["If a run is on another machine", "connect to it first"],
        ),
        (
            Language::De,
            [
                "Ist ein Lauf auf einer anderen Maschine",
                "verbinde dich zuerst mit ihm",
            ],
        ),
    ] {
        assert_in_order(&action_reason("no_resumable_run", language), &steps);
    }
}

#[test]
fn a_run_that_did_not_begin_elsewhere_is_continued_if_it_is_in_the_list() {
    // A run that was only to go on there keeps what it has. Started again it would lose that.
    for (language, listed, goes_on) in [
        (
            Language::En,
            "still in the list of runs",
            "continue it instead",
        ),
        (
            Language::De,
            "noch in der Liste der Läufe",
            "setze ihn stattdessen fort",
        ),
    ] {
        for code in ["EL-REMOTE-119", "EL-REMOTE-122"] {
            let [_, _, fix] = explanation(code, language);
            let after = fix.split_once(listed).map(|(_, after)| after);
            assert!(
                after.is_some_and(|after| after.contains(goes_on)),
                "{code} {language:?}: {fix}"
            );
        }
    }
}

#[test]
fn what_a_start_left_on_a_machine_goes_when_the_run_is_connected_to() {
    // The run stays in the list until then, and it goes on nowhere before.
    for (language, connects, by_hand) in [
        (
            Language::En,
            "Connect to the run",
            "remove the folder of the run",
        ),
        (
            Language::De,
            "Verbinde dich mit dem Lauf",
            "entferne den Ordner des Laufs",
        ),
    ] {
        let [_, _, fix] = explanation("EL-REMOTE-059", language);
        assert!(fix.contains(connects), "{language:?}: {fix}");
        assert!(!fix.contains(by_hand), "{language:?}: {fix}");
    }
}

#[test]
fn a_run_that_ended_without_a_word_may_have_met_a_full_disk() {
    // An event the machine cannot write down ends the run there without a last one.
    for (language, disk, space) in [
        (Language::En, "A full disk", "free disk space"),
        (Language::De, "volle Festplatte", "freien Platz"),
    ] {
        let [_, why, fix] = explanation("EL-CORE-182", language);
        assert!(why.contains(disk), "{language:?}: {why}");
        assert!(fix.contains(space), "{language:?}: {fix}");
    }
}

#[test]
fn a_run_whose_report_is_gone_goes_on_only_after_it_is_given_up() {
    // Connecting finds the same every time, and the run goes on nowhere while files of it may
    // still be on the machine.
    for (language, gives_up, goes_on) in [
        (
            Language::En,
            "go on without the machine",
            "continue the run",
        ),
        (
            Language::De,
            "mach ohne die Maschine weiter",
            "setze den Lauf",
        ),
    ] {
        let [_, _, fix] = explanation("EL-WORKER-035", language);
        let after = fix.split_once(gives_up).map(|(_, after)| after);
        assert!(
            after.is_some_and(|after| after.contains(goes_on)),
            "{language:?}: {fix}"
        );
    }
}

#[test]
fn a_lost_connection_does_not_say_that_nobody_stopped_the_run() {
    // The connection can break after the run was asked to stop, too, and so can the project be
    // closed.
    for (language, stopped, going_on) in [
        (Language::En, "stopped", "may be going on there"),
        (
            Language::De,
            "angehalten",
            "ielleicht rechnet er dort weiter",
        ),
    ] {
        for (table, key) in [
            ("news", "reconnecting"),
            ("said", "goes_on"),
            ("said", "left_on_close"),
        ] {
            let text = window_text(&["train_place", table], key, language);
            assert!(!text.contains(stopped), "{language:?} {key}: {text}");
            assert!(text.contains(going_on), "{language:?} {key}: {text}");
        }
    }
}

#[test]
fn a_run_without_a_connection_sends_the_user_to_the_cause() {
    // Every end that may leave the run going has this one text, also when the machine answered:
    // it refused the login, or the folder of the run is missing there.
    for (language, cause, folder) in [
        (
            Language::En,
            "technical details name another cause",
            "the folder of the run",
        ),
        (
            Language::De,
            "technischen Einzelheiten einen anderen Grund",
            "den Ordner des Laufs",
        ),
    ] {
        let [_, _, fix] = explanation("EL-CORE-181", language);
        assert!(fix.contains(cause), "{language:?}: {fix}");
        assert!(fix.contains(folder), "{language:?}: {fix}");
    }
}

/// The button of the window that stops a run, as a text names it.
fn pause_button(language: Language) -> String {
    let label = window_text(&["train", "run"], "pause", language);
    match language {
        Language::En => format!("“{label}”"),
        Language::De => format!("„{label}“"),
    }
}

#[test]
fn a_run_that_goes_on_elsewhere_costs_money_until_somebody_stops_it() {
    // Nothing that fails on this computer stops such a run. So the user has to know that it goes
    // on, what that costs and how it is stopped, also if there is no way to connect.
    for (language, costs, failure, again, off) in [
        (
            Language::En,
            "costing money",
            "a full drive",
            "connect to the run again",
            "switch the machine off",
        ),
        (
            Language::De,
            "kostet das weiter Geld",
            "ein volles Laufwerk",
            "Verbinde dich dann wieder mit dem Lauf",
            "schalte sie ab",
        ),
    ] {
        let pause = pause_button(language);
        let [what, why, fix] = explanation("EL-CORE-181", language);
        assert!(what.contains(costs), "{language:?}: {what}");
        assert!(why.contains(failure), "{language:?}: {why}");
        assert_in_order(&fix, &[again, &pause, off]);
        let there = window_text(&["train_place"], "run_there", language);
        assert!(there.contains(costs), "{language:?}: {there}");
        assert!(there.contains(&pause), "{language:?}: {there}");
    }
}

#[test]
fn a_file_of_a_run_elsewhere_may_have_found_no_room_here() {
    // `easylabs-remote`: one code for every file of this computer that cannot be used.
    for (language, room) in [
        (Language::En, "room on the drive"),
        (Language::De, "Platz auf dem Laufwerk"),
    ] {
        let [_, _, fix] = explanation("EL-REMOTE-033", language);
        assert!(fix.contains(room), "{language:?}: {fix}");
    }
}

#[test]
fn a_missing_graphics_card_is_looked_for_on_the_computer_that_was_to_compute() {
    // The run may have gone to another machine. That one has Linux and is often a container,
    // which hands the card on to Vulkan only if it was created for that.
    for (language, here, linux) in [
        (Language::En, "this computer", "On Linux"),
        (Language::De, "diesem Rechner", "Unter Linux"),
    ] {
        let [what, _, fix] = explanation("EL-API-401", language);
        assert!(!what.contains(here), "{language:?}: {what}");
        let steps = [
            linux,
            "vulkaninfo --summary",
            "llvmpipe",
            "NVIDIA_DRIVER_CAPABILITIES",
            "graphics",
        ];
        assert_in_order(&fix, &steps);
    }
}

#[test]
fn a_list_of_machines_that_is_replaced_is_kept_for_the_runs_it_knows() {
    // A run notes a random identifier of its connection. In another list the same machine has
    // another one, even if it is entered with the same connection.
    for (language, keeps, other_list) in [
        (
            Language::En,
            "Keep the file",
            "your list of machines is another one",
        ),
        (
            Language::De,
            "Heb die Datei auf",
            "Liste der Maschinen ist inzwischen eine andere",
        ),
    ] {
        let [_, _, fix] = explanation("EL-REMOTE-120", language);
        assert!(fix.contains(keeps), "{language:?}: {fix}");
        let [_, why, fix] = explanation("EL-CORE-185", language);
        assert!(why.contains(other_list), "{language:?}: {why}");
        assert!(fix.contains("machines.json"), "{language:?}: {fix}");
    }
}

#[test]
fn a_run_behind_another_connection_is_looked_for_before_it_is_given_up() {
    // Only the user knows whether the new connection leads to the same machine. The folder of the
    // run proves it, and without it nothing changes.
    for (language, steps) in [
        (
            Language::En,
            [
                "If it is the same machine",
                "looks for the folder of the run",
                "changes nothing",
                "enter the old connection again",
                "machines.json",
                "go on without the machine",
            ],
        ),
        (
            Language::De,
            [
                "Ist es dieselbe Maschine",
                "sucht dort zuerst den Ordner des Laufs",
                "ändert nichts",
                "die alte Verbindung wieder ein",
                "machines.json",
                "mach ohne die Maschine weiter",
            ],
        ),
    ] {
        let [_, _, fix] = explanation("EL-CORE-185", language);
        assert_in_order(&fix, &steps);
    }
    for (language, unchanged) in [
        (Language::En, "Nothing was changed, here or there"),
        (Language::De, "Hier und dort wurde nichts geändert"),
    ] {
        let [_, why, _] = explanation("EL-REMOTE-124", language);
        assert!(why.contains(unchanged), "{language:?}: {why}");
    }
}

#[test]
fn a_run_whose_folder_is_missing_is_given_up_only_after_a_look_at_the_disks() {
    // A folder that is not found may lie on a disk that is missing.
    for (language, steps) in [
        (
            Language::En,
            ["disks", "onnect again", "go on without the machine"],
        ),
        (
            Language::De,
            [
                "Festplatten",
                "erbinde dich",
                "mach ohne die Maschine weiter",
            ],
        ),
    ] {
        for code in ["EL-REMOTE-121", "EL-REMOTE-123", "EL-REMOTE-124"] {
            let [_, _, fix] = explanation(code, language);
            assert_in_order(&fix, &steps);
        }
    }
}

/// Where the settings list the machines of a person, as the texts name the place.
fn list_of_machines(language: Language) -> String {
    let shell = read(match language {
        Language::En => include_str!("../../easylabs-gui/locales/shell.en.toml"),
        Language::De => include_str!("../../easylabs-gui/locales/shell.de.toml"),
    });
    let all = shell["settings"]["show_all"]
        .as_str()
        .expect("the button that shows every setting");
    let title = window_text(&["machines"], "title", language);
    match language {
        Language::En => format!("in the settings under “{title}” (visible with “{all}”)"),
        Language::De => format!("in den Einstellungen unter „{title}“ (sichtbar mit „{all}“)"),
    }
}

#[test]
fn a_machine_whose_connection_is_to_be_looked_at_is_found_in_the_settings() {
    // The settings have many parts, and the one with the machines shows only with all of them.
    for language in [Language::En, Language::De] {
        let place = list_of_machines(language);
        for code in [
            "EL-CORE-184",
            "EL-CORE-185",
            "EL-REMOTE-101",
            "EL-REMOTE-104",
            "EL-REMOTE-114",
            "EL-REMOTE-115",
            "EL-REMOTE-124",
        ] {
            let [_, _, fix] = explanation(code, language);
            assert!(fix.contains(&place), "{code} {language:?}: {fix}");
        }
    }
}

#[test]
fn a_sign_in_to_google_is_not_asked_for_while_no_program_offers_one() {
    // `easylabs-remote` can sign in to Colab, but neither the window nor the command line lets
    // anybody do it. The texts say so, and what computes a run instead.
    for (language, not_offered) in [
        (Language::En, "does not offer Colab yet"),
        (Language::De, "bietet Colab noch nicht an"),
    ] {
        let place = list_of_machines(language);
        for number in 1..=7 {
            let [_, _, fix] = explanation(&format!("EL-REMOTE-00{number}"), language);
            assert_in_order(&fix, &[not_offered, &place]);
        }
    }
}

#[test]
fn everything_that_makes_another_connection_is_named() {
    // `easylabs-remote`, `machines/list.rs`: the identifier of a connection hangs on these.
    for (language, parts) in [
        (Language::En, ["address", "port", "account", "folder"]),
        (Language::De, ["Adresse", "Port", "Konto", "Ordner"]),
    ] {
        let help = window_text(&["machines", "field_help"], "name", language);
        for part in parts {
            assert!(help.contains(part), "{language:?}: {part}: {help}");
        }
    }
}

#[test]
fn minus_infinity_is_not_called_small() {
    // "Infinitely small" reads as "almost zero", the opposite of a loss without a bound.
    for (language, name, wrong) in [
        (Language::En, "minus infinity", "small"),
        (Language::De, "minus unendlich", "klein"),
    ] {
        let text = window_text(&["train", "value"], "minus_infinity", language);
        assert!(text.contains(name) && !text.contains(wrong), "{text}");
    }
}

#[test]
fn the_same_seed_repeats_a_run_only_under_the_conditions_it_needs() {
    // A graphics card may differ from run to run, and another setting is another run.
    for (language, processor, rest) in [
        (
            Language::En,
            "processor",
            "the rest of the recipe is the same",
        ),
        (Language::De, "Prozessor", "bei sonst gleichem Rezept"),
    ] {
        let help = window_text(&["train", "field_help"], "seed", language);
        assert!(help.contains(processor) && help.contains(rest), "{help}");
        for code in ["EL-CORE-103", "EL-CMP-032"] {
            let [_, why, _] = explanation(code, language);
            assert!(why.contains(processor), "{code}: {why}");
        }
    }
}

/// Every text of every error, with its code, as one text per error.
fn all_explanations(language: Language) -> Vec<(String, String)> {
    texts(language)["error"]
        .as_table()
        .expect("the errors are a table")
        .keys()
        .map(|code| (code.clone(), explanation(code, language).join("\n")))
        .collect()
}

#[test]
fn the_errors_call_the_update_and_catalog_buttons_what_the_window_calls_them() {
    let shell = [
        include_str!("../../easylabs-gui/locales/shell.en.toml"),
        include_str!("../../easylabs-gui/locales/shell.de.toml"),
    ];
    let library = [
        include_str!("../../easylabs-gui/locales/library.en.toml"),
        include_str!("../../easylabs-gui/locales/library.de.toml"),
    ];
    for (index, language) in [Language::En, Language::De].into_iter().enumerate() {
        let update = read(shell[index])["update"]["check"]
            .as_str()
            .expect("the button that looks for updates")
            .to_owned();
        assert!(
            library[index].contains(&format!("load = \"{}\"", catalog_button(language))),
            "{language:?}: the button that loads the catalog has another name"
        );
        let mut updates = 0;
        let mut catalogs = 0;
        for (code, text) in all_explanations(language) {
            assert!(
                !text.contains("Nach Aktualisierungen suchen"),
                "{code} names a button the window does not have: {text}"
            );
            updates += usize::from(text.contains(&update));
            catalogs += usize::from(text.contains(catalog_button(language)));
            // The catalog comes with a button of its own; the check for updates only asks
            // for a newer EasyLabs.
            if code.starts_with("EL-COMP-") {
                let lower = text.to_lowercase();
                for wrong in [
                    "check for updates",
                    "updates suchen",
                    "nach aktualisierungen",
                ] {
                    assert!(!lower.contains(wrong), "{code}: {text}");
                }
            }
        }
        assert!(updates >= 9, "{language:?}: {updates}");
        assert!(catalogs >= 3, "{language:?}: {catalogs}");
    }
}

/// The button of the area Library that downloads the catalog of components.
fn catalog_button(language: Language) -> &'static str {
    match language {
        Language::En => "Download the catalog from the source",
        Language::De => "Katalog von der Quelle herunterladen",
    }
}
