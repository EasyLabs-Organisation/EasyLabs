//! The lines the worker prints and the resource samples it measures.

mod common;

use common::{remote, worker::RESOURCES};
use easylabs_remote::{
    EndReason, FollowSettings, Frame, GpuSample, Lane, MemInfo, ResourceSample, cancel_command,
    follow_command, parse_cgroup_memory_max, parse_frame, parse_meminfo, parse_nvidia_smi,
    start_command,
};
use std::time::Duration;

#[test]
fn frames_are_read_and_other_lines_are_left_alone() {
    let event = r#"{"event":"step","step":1,"loss":0.5,"learning_rate":0.001}"#;
    assert_eq!(
        parse_frame(&format!("@easylabs/1 event 120 {event}")).expect("event"),
        Some(Frame::Event {
            end: 120,
            line: event.to_owned()
        })
    );
    assert_eq!(
        parse_frame("@easylabs/1 started 4242").expect("started"),
        Some(Frame::Started { pid: 4242 })
    );
    assert_eq!(
        parse_frame(r#"@easylabs/1 engine {"name":"burn","version":"0.21.0"}"#).expect("engine"),
        Some(Frame::Engine(easylabs_ir::EngineInfo {
            name: "burn".to_owned(),
            version: "0.21.0".to_owned(),
        }))
    );
    for wrong in [
        "engine burn",
        r#"engine {"name":"burn"}"#,
        r#"engine {"name":"","version":"1"}"#,
        r#"engine {"name":"a\nb","version":"1"}"#,
        r#"engine ["burn","1"]"#,
    ] {
        assert!(
            parse_frame(&format!("@easylabs/1 {wrong}")).is_err(),
            "{wrong}"
        );
    }
    assert_eq!(
        parse_frame("@easylabs/1 beat 77 alive").expect("beat"),
        Some(Frame::Beat {
            offset: 77,
            alive: true
        })
    );
    assert_eq!(
        parse_frame("@easylabs/1 beat 77 exited").expect("beat"),
        Some(Frame::Beat {
            offset: 77,
            alive: false
        })
    );
    assert_eq!(
        parse_frame("@easylabs/1 end 900 final").expect("end"),
        Some(Frame::End {
            offset: 900,
            reason: EndReason::Final
        })
    );
    assert_eq!(
        parse_frame("@easylabs/1 end 900 gone").expect("end"),
        Some(Frame::End {
            offset: 900,
            reason: EndReason::Gone
        })
    );
    assert_eq!(
        parse_frame("@easylabs/1 cancel-sent").expect("cancel"),
        Some(Frame::CancelSent)
    );
    assert_eq!(
        parse_frame("@easylabs/1 not-running").expect("cancel"),
        Some(Frame::NotRunning)
    );
    assert_eq!(
        parse_frame("@easylabs/1 error EL-WORKER-002 the job file is missing").expect("error"),
        Some(Frame::Error {
            code: easylabs_remote::PlainCode::new("EL-WORKER-002").expect("code"),
            message: easylabs_remote::RemoteText::new("the job file is missing")
        })
    );
    match parse_frame(&format!("@easylabs/1 resources {RESOURCES}")).expect("resources") {
        Some(Frame::Resources(sample)) => assert_eq!(sample.ram_used_mib, 2048),
        other => panic!("{other:?}"),
    }
    for plain in [
        "",
        "warning: something",
        "easylabs/1 event 1 {}",
        " @easylabs/1 beat 1 alive",
    ] {
        assert_eq!(parse_frame(plain).expect(plain), None, "{plain:?}");
    }
    for broken in [
        "@easylabs/1 event x {}",
        "@easylabs/1 event 12",
        "@easylabs/1 beat 1 maybe",
        "@easylabs/1 end 3 later",
        "@easylabs/1 started",
        "@easylabs/1 resources {",
        "@easylabs/1 teleport",
        "@easylabs/2 beat 1 alive",
    ] {
        let error = parse_frame(broken).expect_err(broken);
        assert_eq!(error.code(), "EL-REMOTE-043", "{broken}");
    }
}

#[test]
fn worker_commands_are_written_as_agreed() {
    let worker = remote("/content/easylabs/bin/easylabs-worker");
    let start = start_command(
        &worker,
        &remote("/content/r/job.json"),
        &remote("/content/r/events.jsonl"),
        &remote("/content/r"),
    );
    assert_eq!(start.program, "/content/easylabs/bin/easylabs-worker");
    assert_eq!(
        start.args,
        [
            "remote",
            "start",
            "--job",
            "/content/r/job.json",
            "--events",
            "/content/r/events.jsonl",
            "--run-dir",
            "/content/r"
        ]
    );
    assert_eq!(start.lane, Lane::Control);
    let follow = follow_command(
        &worker,
        &remote("/content/r/events.jsonl"),
        345,
        &FollowSettings {
            heartbeat: Duration::from_secs(10),
            resources_every: Duration::from_millis(2500),
        },
    );
    assert_eq!(
        follow.args,
        [
            "remote",
            "follow",
            "--events",
            "/content/r/events.jsonl",
            "--from",
            "345",
            "--heartbeat-ms",
            "10000",
            "--resources-ms",
            "2500"
        ]
    );
    assert_eq!(follow.lane, Lane::Main);
    let cancel = cancel_command(&worker, &remote("/content/r"));
    assert_eq!(cancel.args, ["remote", "cancel", "--run-dir", "/content/r"]);
    assert_eq!(cancel.lane, Lane::Control);
}

#[test]
fn resource_samples_are_read_checked_and_written_back() {
    let sample = ResourceSample::from_json(RESOURCES).expect("sample");
    assert_eq!(sample.schema_version, 1);
    assert_eq!(sample.ram_total_mib, 12_976);
    assert_eq!(sample.ram_limit_mib, None);
    assert_eq!(sample.cpu_percent, Some(41));
    assert_eq!(
        sample.gpus,
        vec![GpuSample {
            index: 0,
            name: "Tesla T4".into(),
            mem_used_mib: 3000,
            mem_total_mib: 15_360,
            util_percent: Some(88),
            temperature_c: Some(61),
        }]
    );
    let again = ResourceSample::from_json(&sample.to_json().expect("json")).expect("again");
    assert_eq!(again, sample);
    let minimal = r#"{"schema_version":1,"at_ms":0,"ram_used_mib":1,"ram_total_mib":2,"gpus":[]}"#;
    assert!(ResourceSample::from_json(minimal).is_ok());
    for (what, bad) in [
        (
            "unknown field",
            RESOURCES.replace("\"at_ms\"", "\"at_ms\":1,\"extra\""),
        ),
        (
            "newer schema",
            RESOURCES.replace("\"schema_version\":1", "\"schema_version\":2"),
        ),
        (
            "util over 100",
            RESOURCES.replace("\"util_percent\":88", "\"util_percent\":101"),
        ),
        (
            "cpu over 100",
            RESOURCES.replace("\"cpu_percent\":41", "\"cpu_percent\":140"),
        ),
        (
            "used over total",
            RESOURCES.replace("\"ram_used_mib\":2048", "\"ram_used_mib\":99999"),
        ),
        (
            "gpu used over total",
            RESOURCES.replace("\"mem_used_mib\":3000", "\"mem_used_mib\":99999"),
        ),
        ("not JSON", "{".to_owned()),
        ("a list", "[1,2,3]".to_owned()),
    ] {
        let error = ResourceSample::from_json(&bad).expect_err(what);
        assert_eq!(error.code(), "EL-REMOTE-043", "{what}");
    }
}

#[test]
fn meminfo_cgroup_and_nvidia_smi_are_read() {
    let meminfo = "MemTotal:       13290456 kB\nMemFree:         9000000 kB\nMemAvailable:   12000000 kB\nBuffers:          100 kB\n";
    assert_eq!(
        parse_meminfo(meminfo),
        Some(MemInfo {
            total_mib: 12_978,
            available_mib: 11_718
        })
    );
    assert_eq!(parse_meminfo("MemTotal: 1 kB\n"), None);
    assert_eq!(parse_cgroup_memory_max("max\n"), None);
    assert_eq!(parse_cgroup_memory_max("13958643712\n"), Some(13_312));
    assert_eq!(parse_cgroup_memory_max("lots"), None);
    let smi = "0, Tesla T4, 3000, 15360, 88, 61\n1, NVIDIA L4, 10, 23034, [N/A], [N/A]\n";
    assert_eq!(
        parse_nvidia_smi(smi).expect("gpus"),
        vec![
            GpuSample {
                index: 0,
                name: "Tesla T4".into(),
                mem_used_mib: 3000,
                mem_total_mib: 15_360,
                util_percent: Some(88),
                temperature_c: Some(61),
            },
            GpuSample {
                index: 1,
                name: "NVIDIA L4".into(),
                mem_used_mib: 10,
                mem_total_mib: 23_034,
                util_percent: None,
                temperature_c: None,
            },
        ]
    );
    assert_eq!(parse_nvidia_smi("").expect("no gpu"), vec![]);
    assert_eq!(
        parse_nvidia_smi("0, T4, x, 1, 2, 3")
            .expect_err("bad")
            .code(),
        "EL-REMOTE-043"
    );
}
