use super::is_call_program;
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

pub struct Process {
    pub parent: u32,
    pub name: String,
}

pub type Processes = HashMap<u32, Process>;

pub fn main_call_process(processes: &Processes) -> Option<u32> {
    processes
        .iter()
        .filter(|(_, process)| is_call_program(&process.name))
        .map(|(id, _)| *id)
        .max_by_key(|id| (tree_size(processes, *id), Reverse(*id)))
}

fn tree_size(processes: &Processes, root: u32) -> usize {
    let mut tree = HashSet::from([root]);
    let mut pending = vec![root];
    while let Some(current) = pending.pop() {
        for (id, process) in processes {
            if process.parent == current && tree.insert(*id) {
                pending.push(*id);
            }
        }
    }
    tree.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: u32 = 500;

    fn processes(list: &[(u32, u32, &str)]) -> Processes {
        let entries = list.iter().map(|(id, parent, name)| {
            let process = Process {
                parent: *parent,
                name: name.to_string(),
            };
            (*id, process)
        });
        entries.collect()
    }

    fn always_finds_the_main_process(list: &[(u32, u32, &str)]) {
        for _ in 0..200 {
            assert_eq!(main_call_process(&processes(list)), Some(MAIN));
        }
    }

    #[test]
    fn helpers_are_not_mistaken_for_the_main_process() {
        always_finds_the_main_process(&[
            (10, 4, "explorer.exe"),
            (MAIN, 10, "Discord.exe"),
            (510, MAIN, "Discord.exe"),
            (520, MAIN, "Discord.exe"),
            (530, MAIN, "DiscordSystemHelper.exe"),
            (540, MAIN, "DiscordSystemHelper.exe"),
        ]);
    }

    #[test]
    fn helpers_outside_the_tree_do_not_win() {
        always_finds_the_main_process(&[
            (20, 10, "Update.exe"),
            (30, 20, "DiscordSystemHelper.exe"),
            (MAIN, 20, "Discord.exe"),
            (510, MAIN, "Discord.exe"),
        ]);
    }

    #[test]
    fn reused_ids_do_not_hang_the_search() {
        let tree = processes(&[(1, 2, "Discord.exe"), (2, 1, "Discord.exe")]);
        assert_eq!(main_call_process(&tree), Some(1));
        assert_eq!(main_call_process(&processes(&[(1, 0, "cs2.exe")])), None);
    }
}
