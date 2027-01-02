//! What the rules window shows, without its drawing: the programs a rule can
//! be made for, and a rule's cores as the core picker's choices.

use argus_core::ProcessRow;
use argus_core::actions::CoreLimits;
use argus_core::hardware::CpuInfo;
use argus_core::rules::{CoreChoice, ProcessRule, RuleCores, Unfit};

use crate::cores::{Layout, Means, Part, Picker, Preset};
use crate::model::same_executable_name;
use crate::search_fold;

/// A program to make a rule for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// Its executable's name.
    pub name: String,
    /// How many processes it has now; none for one named by typing alone.
    pub running: usize,
    /// The process that stands for it, for its icon and description: one
    /// with a window of its own where there is one.
    pub process: Option<usize>,
    /// The rule it has already, by its id.
    pub rule: Option<String>,
}

/// The programs to choose from for the text `typed`: first the one it names,
/// running or not, then the others running now whose name or description
/// holds it, those with a window first, then by name.
pub fn programs(processes: &[ProcessRow], rules: &[ProcessRule], typed: &str) -> Vec<Program> {
    programs_for(processes, rules, typed, Default::default())
}

pub fn programs_for(
    processes: &[ProcessRow],
    rules: &[ProcessRule],
    typed: &str,
    power: argus_core::rules::RulePower,
) -> Vec<Program> {
    let query = search_fold::fold(typed.trim());
    let typed = program_name(typed);
    let is_named = |name: &str| {
        let typed = typed.as_deref();
        typed.is_some_and(|typed| same_executable_name(typed, name))
    };
    let mut found: std::collections::HashMap<String, (usize, Program)> = Default::default();
    for (index, process) in processes.iter().enumerate() {
        // The System process and Idle take no rule.
        if process.pid <= 4 || process.name.is_empty() {
            continue;
        }
        match found.entry(process.name.to_lowercase()) {
            std::collections::hash_map::Entry::Occupied(mut known) => {
                let (shown, known) = known.get_mut();
                known.running += 1;
                if process.app_window && !processes[*shown].app_window {
                    *shown = index;
                }
            }
            std::collections::hash_map::Entry::Vacant(new) => {
                let program = Program {
                    name: process.name.to_string(),
                    running: 1,
                    process: None,
                    rule: None,
                };
                new.insert((index, program));
            }
        }
    }
    let mut listed: Vec<((bool, bool, String), Program)> = found
        .into_iter()
        .filter(|(name, (shown, _))| {
            let described = processes[*shown].description.as_deref();
            is_named(name)
                || search_fold::contains(name, &query)
                || described.is_some_and(|text| search_fold::contains(text, &query))
        })
        .map(|(name, (shown, mut program))| {
            program.process = Some(shown);
            let order = (!is_named(&name), !processes[shown].app_window, name);
            (order, program)
        })
        .collect();
    listed.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let named = listed.first().is_some_and(|(order, _)| !order.0);
    let typed = typed.clone().filter(|_| !named).map(|name| Program {
        name,
        running: 0,
        process: None,
        rule: None,
    });
    typed
        .into_iter()
        .chain(listed.into_iter().map(|(_, program)| program))
        .map(|mut program| {
            program.rule = rules
                .iter()
                .find(|rule| {
                    rule.schedule.power == power && same_executable_name(&rule.name, &program.name)
                })
                .map(|rule| rule.id.clone());
            program
        })
        .collect()
}

/// The program that typed or pasted text names: the last part of a path, with
/// `.exe` where it has no extension. None for what no file is called.
pub fn program_name(typed: &str) -> Option<String> {
    let typed = typed.trim().trim_matches('"');
    let name = typed.rsplit(['\\', '/']).next()?.trim();
    let named = !name.trim_matches('.').is_empty()
        && !name.contains(|c: char| c.is_control() || ":*?\"<>|".contains(c));
    if !named {
        return None;
    }
    let extension = name.rsplit_once('.').is_some_and(|(stem, extension)| {
        !stem.is_empty()
            && !extension.is_empty()
            && extension.len() <= 4
            && extension.chars().all(|c| c.is_ascii_alphanumeric())
    });
    Some(if extension {
        name.to_owned()
    } else {
        format!("{}.exe", name.trim_end_matches('.'))
    })
}

/// How many processes of the program `name` run now, and the one that stands
/// for them.
pub fn running<'a>(processes: &'a [ProcessRow], name: &str) -> (usize, Option<&'a ProcessRow>) {
    let mut count = 0;
    let mut shown: Option<&ProcessRow> = None;
    for process in processes
        .iter()
        .filter(|process| same_executable_name(&process.name, name))
    {
        count += 1;
        if shown.is_none_or(|shown| process.app_window && !shown.app_window) {
            shown = Some(process);
        }
    }
    (count, shown)
}

/// What a rule stores for a choice between the parts of the processor: the
/// part it means rather than its numbers.
pub fn choice(layout: &Layout, preset: &Preset) -> CoreChoice {
    let large = |preset: &Preset| matches!(preset.part, Some(Part::Cache { large: true, .. }));
    match preset.part {
        None | Some(Part::Whole) => CoreChoice::All,
        Some(Part::Performance) => CoreChoice::Performance,
        Some(Part::Efficient) => CoreChoice::Efficient,
        Some(Part::LowPower) => CoreChoice::LowPower,
        // "The larger cache" says which one only where one is.
        Some(Part::Cache { .. })
            if large(preset) && layout.presets().iter().filter(|p| large(p)).count() == 1 =>
        {
            CoreChoice::LargeCache
        }
        Some(Part::Cache { index, .. }) => CoreChoice::Cache {
            index: index as u16,
        },
        Some(Part::Group(index)) => CoreChoice::Group { index },
    }
}

/// The cores chosen in `picker`, as a rule stores them; None with none
/// chosen. Those of a part of the processor stand for that part.
pub fn chosen(picker: &Picker, cpu: &CpuInfo) -> Option<RuleCores> {
    let numbers = picker.numbers();
    if numbers.is_empty() {
        return None;
    }
    let choice = match picker.layout.named(&numbers) {
        Some(preset) => choice(&picker.layout, &preset),
        None => CoreChoice::Listed {
            processors: picker.layout.processors(numbers),
            processor: cpu.name.clone(),
            logical: cpu.threads.len() as u32,
        },
    };
    Some(RuleCores {
        affinity: picker.means() == Means::Affinity,
        choice,
    })
}

/// What a program is kept to by a rule's cores, for the picker to open on.
pub fn limits(cores: &RuleCores, cpu: &CpuInfo) -> Result<CoreLimits, Unfit> {
    let change = cores.change(cpu)?;
    Ok(CoreLimits {
        sets: change.sets.unwrap_or_default(),
        affinity: change.affinity.unwrap_or_default(),
    })
}

/// The cores a rule made from a running program takes over from it.
pub fn taken_over(limits: &CoreLimits, cpu: &CpuInfo) -> Option<RuleCores> {
    if limits.is_free() {
        return None;
    }
    chosen(&Picker::new(Layout::of(cpu)?, Some(limits.clone())), cpu)
}

/// A custom launch grace is a whole number of seconds. Zero is reserved for Off.
pub fn launch_seconds(input: &str) -> Option<u32> {
    let value = input.trim();
    if !value.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    value.parse().ok().filter(|n| *n != 0)
}

#[cfg(test)]
mod tests {
    use super::{choice, chosen, limits, program_name, programs, running, taken_over};
    use crate::cores::{Layout, Means, Picker};
    use argus_core::ProcessRow;
    use argus_core::actions::{CoreLimits, Processors};
    use argus_core::hardware::{CpuInfo, CpuThread, L3Cache};
    use argus_core::rules::{CoreChoice, ProcessRule, RuleCores, Unfit};

    fn row(pid: u32, name: &str, app_window: bool) -> ProcessRow {
        ProcessRow {
            pid,
            name: name.into(),
            app_window,
            ..Default::default()
        }
    }

    #[test]
    fn a_program_is_listed_once_and_those_with_windows_come_first() {
        let mut mail = row(30, "mail.exe", true);
        mail.description = Some("Contoso Mail".into());
        let processes = [
            row(4, "System", false),
            row(10, "agent.exe", false),
            row(20, "Browser.exe", false),
            row(21, "browser.exe", true),
            mail,
        ];
        let rules = [ProcessRule {
            id: "a".into(),
            name: "AGENT.EXE".into(),
            ..Default::default()
        }];
        let listed = programs(&processes, &rules, "");
        let names: Vec<&str> = listed.iter().map(|program| program.name.as_str()).collect();
        assert_eq!(names, ["Browser.exe", "mail.exe", "agent.exe"]);
        assert_eq!((listed[0].running, listed[0].process), (2, Some(3)));
        assert_eq!(listed[2].rule.as_deref(), Some("a"));
        assert!(listed[0].rule.is_none());
        // By name or by description, whatever the case; what is typed is
        // offered as a program of its own first.
        let found = |query| {
            let found = programs(&processes, &rules, query);
            found
                .into_iter()
                .map(|p| (p.name, p.running))
                .collect::<Vec<_>>()
        };
        let named = |name: &str, running| (name.to_owned(), running);
        assert_eq!(
            found("CONTOSO"),
            [named("CONTOSO.exe", 0), named("mail.exe", 1)]
        );
        assert_eq!(
            found(" brow "),
            [named("brow.exe", 0), named("Browser.exe", 2)]
        );
        assert_eq!(found("???"), []);
        // One that runs is not offered twice, by its path either.
        assert_eq!(found("browser"), [named("Browser.exe", 2)]);
        assert_eq!(found(r"D:\Contoso\Agent.exe"), [named("agent.exe", 1)]);
        let (count, shown) = running(&processes, "BROWSER.exe");
        assert_eq!((count, shown.unwrap().pid), (2, 21));
        assert_eq!(running(&processes, "gone.exe").0, 0);
    }

    #[test]
    fn typed_text_names_a_program_as_windows_would() {
        for (typed, name) in [
            ("game", Some("game.exe")),
            (" Game.EXE ", Some("Game.EXE")),
            (r#""D:\Games\Contoso\play.exe""#, Some("play.exe")),
            ("C:/tools/run.com", Some("run.com")),
            // A version is no extension, and neither is a long ending.
            ("app 2.5.beta-1", Some("app 2.5.beta-1.exe")),
            ("play.", Some("play.exe")),
            ("", None),
            ("..", None),
            (r"C:\Games\", None),
            ("what?", None),
            ("a|b", None),
        ] {
            assert_eq!(program_name(typed).as_deref(), name, "{typed}");
        }
    }

    fn cpu(threads: impl Iterator<Item = CpuThread>, caches: &[u64]) -> CpuInfo {
        let mut cpu = CpuInfo::default();
        cpu.name = "Contoso".into();
        cpu.threads = threads.collect();
        cpu.l3_caches = caches
            .iter()
            .map(|size| L3Cache {
                bytes: size << 20,
                ..Default::default()
            })
            .collect();
        cpu
    }

    /// Processors of every make the layout draws apart.
    fn processors() -> Vec<CpuInfo> {
        let thread = |processor: u8| CpuThread {
            processor,
            core: processor.into(),
            ..Default::default()
        };
        vec![
            cpu((0..8).map(thread), &[]),
            // Performance, efficiency and low-power cores.
            cpu(
                (0..10).map(|n| CpuThread {
                    efficient: n >= 4,
                    low_power: n >= 8,
                    ..thread(n)
                }),
                &[],
            ),
            // Two caches, equal and not; three, two of them larger.
            cpu(
                (0..8).map(|n| CpuThread {
                    l3: Some((n / 4).into()),
                    ..thread(n)
                }),
                &[32, 32],
            ),
            cpu(
                (0..8).map(|n| CpuThread {
                    l3: Some((n / 4).into()),
                    ..thread(n)
                }),
                &[32, 96],
            ),
            cpu(
                (0..12).map(|n| CpuThread {
                    l3: Some((n / 4).into()),
                    ..thread(n)
                }),
                &[96, 32, 96],
            ),
            // Two processor groups.
            cpu(
                (0..8).map(|n| CpuThread {
                    group: (n / 4).into(),
                    ..thread(n % 4)
                }),
                &[],
            ),
        ]
    }

    #[test]
    fn a_stored_part_finds_the_cores_the_choice_showed() {
        for (at, cpu) in processors().iter().enumerate() {
            let layout = Layout::of(cpu).unwrap();
            for preset in layout.presets() {
                let stored = RuleCores {
                    affinity: false,
                    choice: choice(&layout, &preset),
                };
                let limits = limits(&stored, cpu).unwrap();
                assert_eq!(
                    layout.numbers(&limits.sets),
                    preset.threads,
                    "processor {at}: {stored:?}"
                );
                // And the picker opened on it stores the same again.
                let picker = Picker::new(layout.clone(), Some(limits));
                assert_eq!(chosen(&picker, cpu), Some(stored));
            }
        }
        let larger = &processors()[3];
        let layout = Layout::of(larger).unwrap();
        assert_eq!(
            layout
                .presets()
                .iter()
                .map(|preset| choice(&layout, preset))
                .collect::<Vec<_>>(),
            [
                CoreChoice::All,
                CoreChoice::Cache { index: 0 },
                CoreChoice::LargeCache
            ]
        );
    }

    #[test]
    fn cores_chosen_one_by_one_keep_their_processor_and_means() {
        let cpu = &processors()[1];
        let layout = Layout::of(cpu).unwrap();
        let mut picker = Picker::new(layout.clone(), None);
        picker.set_means(Means::Affinity);
        picker.set_text("0, 9").unwrap();
        let stored = chosen(&picker, cpu).unwrap();
        assert_eq!(
            stored,
            RuleCores {
                affinity: true,
                choice: CoreChoice::Listed {
                    processors: Processors::of_group(0, 0b10_0000_0001),
                    processor: "Contoso".into(),
                    logical: 10
                }
            }
        );
        let opened = Picker::new(layout, limits(&stored, cpu).ok());
        assert_eq!(
            (opened.numbers(), opened.means()),
            (vec![0, 9], Means::Affinity)
        );
        assert_eq!(limits(&stored, &processors()[0]), Err(Unfit::Elsewhere));
        picker.set_text("").unwrap();
        assert_eq!(chosen(&picker, cpu), None);
        // From a running program: what limits it, and nothing from a free one.
        assert_eq!(taken_over(&CoreLimits::default(), cpu), None);
        let kept = CoreLimits {
            sets: Processors::of_group(0, 0b1111),
            affinity: Processors::default(),
        };
        assert_eq!(
            taken_over(&kept, cpu).map(|cores| cores.choice),
            Some(CoreChoice::Performance)
        );
    }
}
