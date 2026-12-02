use doneyet_core::graph::{GraphNode, JobGraph};
use doneyet_workflow::{WorkflowError, parse, parse_workflow};

fn node(key: &str, name: &str, needs: &[&str]) -> GraphNode {
    GraphNode {
        key: key.to_string(),
        name: name.to_string(),
        needs: needs.iter().map(|need| need.to_string()).collect(),
    }
}

const CI: &str = r#"
name: ci
on:
  push:
    branches: [main]
jobs:
  lint:
    runs-on: ubuntu-latest
    steps:
      - run: cargo clippy
  build:
    name: Build release
    runs-on: ubuntu-latest
    steps:
      - run: cargo build --release
  test:
    needs: build
    strategy:
      matrix:
        os: [ubuntu-latest, macos-latest]
    runs-on: ${{ matrix.os }}
    steps:
      - run: cargo test
  deploy:
    needs: [lint, test]
    runs-on: ubuntu-latest
    steps:
      - run: ./deploy
"#;

#[test]
fn nodes_follow_the_file_order_with_names_and_needs() {
    assert_eq!(
        parse(CI).expect("parses"),
        JobGraph {
            nodes: vec![
                node("lint", "lint", &[]),
                node("build", "Build release", &[]),
                node("test", "test", &["build"]),
                node("deploy", "deploy", &["lint", "test"]),
            ],
        }
    );
}

#[test]
fn file_order_is_kept_even_when_it_is_not_alphabetical() {
    let graph = parse("jobs:\n  zeta: {}\n  alpha: {}\n  mid: {}\n").expect("parses");
    let keys: Vec<&str> = graph.nodes.iter().map(|node| node.key.as_str()).collect();
    assert_eq!(keys, ["zeta", "alpha", "mid"]);
}

#[test]
fn needs_that_name_no_job_of_the_file_are_dropped() {
    let graph = parse("jobs:\n  a: {}\n  b:\n    needs: [a, ghost]\n  c:\n    needs: phantom\n")
        .expect("parses");
    assert_eq!(graph.nodes[1], node("b", "b", &["a"]));
    assert_eq!(graph.nodes[2], node("c", "c", &[]));
}

#[test]
fn expressions_in_names_are_kept_verbatim() {
    let graph = parse(
        "jobs:\n  test:\n    name: Test ${{ matrix.os }} / rust ${{ matrix.rust }}\n    strategy:\n      matrix:\n        os: [a, b]\n        rust: [stable]\n",
    )
    .expect("parses");
    assert_eq!(
        graph.nodes[0].name,
        "Test ${{ matrix.os }} / rust ${{ matrix.rust }}"
    );
}

#[test]
fn a_name_that_is_not_a_string_falls_back_to_the_key() {
    let graph = parse("jobs:\n  build:\n    name: [not, a, name]\n").expect("parses");
    assert_eq!(graph.nodes[0], node("build", "build", &[]));
}

#[test]
fn reusable_workflow_callers_are_nodes_too() {
    let graph = parse(
        "jobs:\n  release:\n    uses: ./.github/workflows/release.yml\n  notify:\n    needs: release\n    uses: acme/shared/.github/workflows/notify.yml@v1\n",
    )
    .expect("parses");
    assert_eq!(
        graph.nodes,
        [
            node("release", "release", &[]),
            node("notify", "notify", &["release"])
        ]
    );
}

#[test]
fn a_matrix_that_runs_more_than_once_is_flagged() {
    let workflow = parse_workflow(CI).expect("parses");
    let matrix: Vec<(&str, bool)> = workflow
        .jobs
        .iter()
        .map(|job| (job.key.as_str(), job.matrix))
        .collect();
    assert_eq!(
        matrix,
        [
            ("lint", false),
            ("build", false),
            ("test", true),
            ("deploy", false)
        ]
    );
}

#[test]
fn a_matrix_of_one_combination_runs_once() {
    let workflow = parse_workflow(
        "jobs:\n  one:\n    strategy:\n      matrix:\n        os: [ubuntu-latest]\n        rust: [stable]\n  included:\n    strategy:\n      matrix:\n        include:\n          - os: ubuntu-latest\n",
    )
    .expect("parses");
    assert!(workflow.jobs.iter().all(|job| !job.matrix), "{workflow:?}");
}

#[test]
fn a_matrix_that_cannot_be_counted_is_assumed_to_run_more_than_once() {
    let workflow = parse_workflow(
        "jobs:\n  dynamic:\n    strategy:\n      matrix: ${{ fromJSON(needs.plan.outputs.matrix) }}\n  excluded:\n    strategy:\n      matrix:\n        os: [a, b]\n        exclude:\n          - os: b\n  included:\n    strategy:\n      matrix:\n        include: [{os: a}, {os: b}]\n  computed:\n    strategy:\n      matrix:\n        os: ${{ fromJSON(inputs.os) }}\n  extended:\n    strategy:\n      matrix:\n        os: [a]\n        include: [{os: a, experimental: true}]\n  templated:\n    strategy:\n      matrix:\n        include: ${{ fromJSON(inputs.include) }}\n",
    )
    .expect("parses");
    assert!(workflow.jobs.iter().all(|job| job.matrix), "{workflow:?}");
}

#[test]
fn the_graph_of_a_workflow_matches_parse() {
    assert_eq!(
        parse_workflow(CI).expect("parses").graph(),
        parse(CI).unwrap()
    );
}

#[test]
fn the_graph_matches_run_job_names() {
    let graph = parse(CI).expect("parses");
    for job in [
        "lint",
        "Build release",
        "test (ubuntu-latest)",
        "test (macos-latest)",
        "deploy",
    ] {
        assert!(graph.node_for(job).is_some(), "{job} has a node");
    }
}

#[test]
fn a_file_without_a_jobs_mapping_is_an_error() {
    for yaml in [
        "name: ci\non: push\n",
        "jobs: [build, test]\n",
        "jobs: build\n",
        "",
        "- just\n- a list\n",
    ] {
        assert_eq!(parse(yaml), Err(WorkflowError::NoJobs), "{yaml:?}");
    }
}

#[test]
fn invalid_yaml_is_an_error() {
    let error = parse("jobs:\n  build: {runs-on: [ubuntu\n").expect_err("invalid");
    assert!(matches!(error, WorkflowError::Yaml(_)), "{error:?}");
    assert!(
        error.to_string().contains("invalid workflow YAML"),
        "{error}"
    );
}

#[test]
fn an_empty_jobs_mapping_is_an_empty_graph() {
    assert_eq!(parse("jobs: {}\n"), Ok(JobGraph::default()));
}

#[test]
fn jobs_with_keys_that_are_not_strings_are_skipped() {
    let graph = parse("jobs:\n  1: {}\n  build: {}\n").expect("parses");
    let keys: Vec<&str> = graph.nodes.iter().map(|node| node.key.as_str()).collect();
    assert_eq!(keys, ["build"]);
}
