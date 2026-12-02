use doneyet_core::graph::{GraphNode, JobGraph, arrange};
use doneyet_core::model::{Job, Phase};

fn node(key: &str, name: &str, needs: &[&str]) -> GraphNode {
    GraphNode {
        key: key.to_string(),
        name: name.to_string(),
        needs: needs.iter().map(|need| need.to_string()).collect(),
    }
}

fn job(id: u64, name: &str) -> Job {
    Job {
        id,
        run_id: 1,
        name: name.to_string(),
        phase: Phase::Queued,
        started_at: None,
        completed_at: None,
        runner_name: None,
        labels: Vec::new(),
        steps: Vec::new(),
    }
}

fn pipeline() -> JobGraph {
    JobGraph {
        nodes: vec![
            node("deploy", "deploy", &["test", "lint"]),
            node("lint", "lint", &[]),
            node("build", "Build it", &[]),
            node("test", "test", &["build"]),
        ],
    }
}

#[test]
fn stages_are_levels_of_the_needs_graph() {
    let graph = pipeline();
    let keys: Vec<Vec<&str>> = graph
        .stages()
        .iter()
        .map(|stage| stage.iter().map(|node| node.key.as_str()).collect())
        .collect();
    assert_eq!(
        keys,
        vec![vec!["lint", "build"], vec!["test"], vec!["deploy"]]
    );
}

#[test]
fn unknown_needs_and_cycles_do_not_break_stages() {
    let graph = JobGraph {
        nodes: vec![
            node("a", "a", &["ghost"]),
            node("b", "b", &["c"]),
            node("c", "c", &["b"]),
        ],
    };
    let stages = graph.stages();
    assert_eq!(stages[0][0].key, "a", "a need that isn't a job is ignored");
    let total: usize = stages.iter().map(Vec::len).sum();
    assert_eq!(total, 3, "every node lands in some stage");
}

#[test]
fn jobs_match_their_workflow_job_by_name() {
    let graph = JobGraph {
        nodes: vec![
            node("test", "test", &[]),
            node("e2e", "E2E ${{ matrix.browser }} on ${{ matrix.os }}", &[]),
            node("release", "release", &[]),
            node("build", "Build it", &[]),
        ],
    };
    let key = |name: &str| graph.node_for(name).map(|node| node.key.clone());
    assert_eq!(key("test").as_deref(), Some("test"));
    assert_eq!(key("test (ubuntu, 20)").as_deref(), Some("test"), "matrix");
    assert_eq!(
        key("release / publish").as_deref(),
        Some("release"),
        "reusable"
    );
    assert_eq!(key("Build it").as_deref(), Some("build"));
    assert_eq!(
        key("E2E firefox on macos").as_deref(),
        Some("e2e"),
        "names with expressions"
    );
    assert_eq!(key("tests"), None);
    assert_eq!(key("E2E firefox"), None);
}

#[test]
fn an_exact_name_beats_a_matrix_prefix() {
    let graph = JobGraph {
        nodes: vec![node("t", "test", &[]), node("tm", "test (mac)", &[])],
    };
    assert_eq!(
        graph.node_for("test (mac)").map(|n| n.key.as_str()),
        Some("tm")
    );
}

#[test]
fn arranging_puts_jobs_in_their_stage_and_keeps_jobs_not_started_yet() {
    let graph = pipeline();
    let jobs = vec![
        job(1, "Build it"),
        job(2, "lint"),
        job(3, "test (a)"),
        job(4, "test (b)"),
        job(5, "stray"),
    ];
    let stages = arrange(Some(&graph), &jobs);
    let shown: Vec<Vec<String>> = stages
        .iter()
        .map(|stage| {
            stage
                .iter()
                .map(|slot| match slot.job {
                    Some(job) => job.name.clone(),
                    None => format!("<{}>", slot.node.expect("pending node").name),
                })
                .collect()
        })
        .collect();
    assert_eq!(
        shown,
        vec![
            vec!["lint", "Build it", "stray"],
            vec!["test (a)", "test (b)"],
            vec!["<deploy>"],
        ]
    );
    let test = &stages[1][0];
    assert_eq!(test.node.map(|n| n.key.as_str()), Some("test"));
}

#[test]
fn without_a_graph_every_job_is_one_stage_in_order() {
    let jobs = vec![job(1, "b"), job(2, "a")];
    let stages = arrange(None, &jobs);
    assert_eq!(stages.len(), 1);
    let names: Vec<&str> = stages[0]
        .iter()
        .map(|slot| slot.job.expect("job").name.as_str())
        .collect();
    assert_eq!(names, ["b", "a"]);
    assert!(stages[0].iter().all(|slot| slot.node.is_none()));
}

#[test]
fn needs_are_named_by_display_name() {
    let graph = pipeline();
    let deploy = graph.node_for("deploy").expect("deploy");
    assert_eq!(graph.need_names(deploy), ["test", "lint"]);
    let test = graph.node_for("test").expect("test");
    assert_eq!(graph.need_names(test), ["Build it"]);
}

#[test]
fn world_graph_round_trips_and_is_optional() {
    let graph = pipeline();
    let json = serde_json::to_string(&graph).expect("serialize");
    let back: JobGraph = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(back, graph);
}

#[test]
fn a_job_named_like_the_key_belongs_to_that_node() {
    let graph = JobGraph {
        nodes: vec![node("build", "build-${{ matrix }}", &[])],
    };
    assert_eq!(
        graph.node_for("build").map(|n| n.key.as_str()),
        Some("build")
    );
    assert_eq!(
        graph.node_for("build-2").map(|n| n.key.as_str()),
        Some("build")
    );
}

#[test]
fn stage_of_counts_the_longest_chain_of_needs() {
    let graph = pipeline();
    assert_eq!(graph.stage_of("lint"), Some(0));
    assert_eq!(graph.stage_of("test"), Some(1));
    assert_eq!(graph.stage_of("deploy"), Some(2));
    assert_eq!(graph.stage_of("ghost"), None);
}

#[test]
fn adjacent_expressions_in_a_name_match_any_text() {
    let graph = JobGraph {
        nodes: vec![node("e2e", "e2e ${{ a }}${{ b }} done", &[])],
    };
    assert_eq!(
        graph
            .node_for("e2e chrome-linux done")
            .map(|n| n.key.as_str()),
        Some("e2e")
    );
    assert_eq!(graph.node_for("e2e chrome-linux"), None);
}
