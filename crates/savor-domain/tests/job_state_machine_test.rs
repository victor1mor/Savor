#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use savor_domain::{Job, JobId, JobState, PlanId};

#[test]
fn test_job_lifecycle_and_state_transitions() {
    let plan_id = PlanId::new();
    let mut job = Job::new(plan_id);

    assert_eq!(job.state, JobState::Queued);
    assert_eq!(job.plan_id, plan_id);
    assert_eq!(job.priority, 0);
    assert_eq!(job.retry_count, 0);

    // Caminho feliz completo da máquina de estados:
    // queued -> resolving -> planned -> waiting -> downloading -> verifying -> post_processing -> committing -> completed
    job.transition_to(JobState::Resolving).unwrap();
    job.transition_to(JobState::Planned).unwrap();
    job.transition_to(JobState::Waiting).unwrap();
    job.transition_to(JobState::Downloading).unwrap();
    job.transition_to(JobState::Verifying).unwrap();
    job.transition_to(JobState::PostProcessing).unwrap();
    job.transition_to(JobState::Committing).unwrap();
    job.transition_to(JobState::Completed).unwrap();

    assert!(job.state.is_terminal());
    assert!(!job.state.is_active());
}

#[test]
fn test_job_pause_resume_and_retry_flows() {
    let plan_id = PlanId::new();
    let mut job = Job::with_details(JobId::new(), plan_id, 10);

    // Transição para downloading e interrupção por pausa
    job.transition_to(JobState::Downloading).unwrap();
    job.transition_to(JobState::Paused).unwrap();
    assert!(job.state.is_paused());

    // Resumo de pausa de volta para downloading
    job.transition_to(JobState::Downloading).unwrap();

    // Falha temporária e id para RetryWait
    job.transition_to(JobState::RetryWait).unwrap();
    assert!(job.state.is_retry_wait());

    // Retentativa re-enfileira o job
    job.transition_to(JobState::Queued).unwrap();
    assert_eq!(job.state, JobState::Queued);
}

#[test]
fn test_invalid_transitions_return_error() {
    let plan_id = PlanId::new();
    let mut job = Job::new(plan_id);

    // Transições proibidas a partir de Queued:
    assert!(job.transition_to(JobState::Completed).is_err());
    assert!(job.transition_to(JobState::Committing).is_err());
    assert!(job.transition_to(JobState::Verifying).is_err());
    assert!(job.transition_to(JobState::PostProcessing).is_err());
}
