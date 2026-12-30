use super::{Programs, is_call_program};
use crate::capture::{is_window, window_process};
use gst::prelude::*;
use std::collections::HashMap;
use windows::Win32::{
    Foundation::CloseHandle,
    System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    },
};

const WHOLE_COMPUTER: &str = "wasapi2src loopback=true low-latency=true";

struct Process {
    parent: u32,
    name: String,
}

pub fn can_isolate_programs() -> bool {
    gst::ElementFactory::make("wasapi2src")
        .build()
        .is_ok_and(|source| source.has_property("loopback-target-pid"))
}

pub fn programs() -> Programs {
    Programs {
        automatic: true,
        names: vec![],
    }
}

pub fn inputs(source: &str, _program: Option<&str>) -> Vec<String> {
    match (is_window(source), can_isolate_programs()) {
        (true, true) => window_process(source)
            .map(only_process)
            .into_iter()
            .collect(),
        (true, false) => vec![],
        (false, true) => vec![all_except(call_process().unwrap_or_else(std::process::id))],
        (false, false) => vec![WHOLE_COMPUTER.into()],
    }
}

fn only_process(id: u32) -> String {
    format!("{WHOLE_COMPUTER} loopback-mode=include-process-tree loopback-target-pid={id}")
}

fn all_except(id: u32) -> String {
    format!("{WHOLE_COMPUTER} loopback-mode=exclude-process-tree loopback-target-pid={id}")
}

fn call_process() -> Option<u32> {
    let processes = processes();
    processes
        .iter()
        .find(|(_, process)| {
            let started_by_itself = processes
                .get(&process.parent)
                .is_some_and(|parent| parent.name == process.name);
            is_call_program(&process.name) && !started_by_itself
        })
        .map(|(id, _)| *id)
}

fn processes() -> HashMap<u32, Process> {
    let mut processes = HashMap::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return processes;
        };
        let mut found = Process32FirstW(snapshot, &mut entry).is_ok();
        while found {
            let length = entry
                .szExeFile
                .iter()
                .position(|letter| *letter == 0)
                .unwrap_or(entry.szExeFile.len());
            let process = Process {
                parent: entry.th32ParentProcessID,
                name: String::from_utf16_lossy(&entry.szExeFile[..length]),
            };
            processes.insert(entry.th32ProcessID, process);
            found = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    processes
}
