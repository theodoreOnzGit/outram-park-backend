//! Explicit threading blocks under Advanced Functions (gh:#2176, stage 8).
//!
//! Nothing here runs a thread. These rules decide what the editor may
//! generate and what it must warn about. A compile pass cannot prove the
//! absence of deadlock, so the barrier warning is always shown.

/// A threading block the researcher places explicitly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadBlock {
    Spawn { name: String },
    Join { group: Vec<String> },
    Mutex,
    Barrier { participants: usize },
}

/// Every threading block needs `std`. The default `no_std + alloc` build
/// must stay buildable, so the generator gates these behind the feature.
pub fn requires_std(block: &ThreadBlock) -> bool {
    match block {
        ThreadBlock::Spawn { .. } | ThreadBlock::Join { .. } | ThreadBlock::Mutex | ThreadBlock::Barrier { .. } => {
            true
        }
    }
}

/// The deadlock warning a barrier always carries, whatever its size.
pub fn barrier_warning(participants: usize) -> String {
    format!(
        "barrier with {participants} participant(s): deadlock is possible if one never arrives, and compiling does not prove otherwise"
    )
}

/// Why a threading block was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadError {
    /// The arrivals do not match the participants the barrier declares.
    BarrierMismatch { declared: usize, arrived: usize },
    /// The thread to join was not spawned in this group.
    UnknownThread { name: String },
}

/// Check that every declared participant arrives.
pub fn check_barrier(declared: usize, arrived: usize) -> Result<(), ThreadError> {
    if declared == arrived {
        Ok(())
    } else {
        Err(ThreadError::BarrierMismatch { declared, arrived })
    }
}

/// Check that a joined thread belongs to the join's group.
pub fn check_join(group: &[String], target: &str) -> Result<(), ThreadError> {
    if group.iter().any(|g| g == target) {
        Ok(())
    } else {
        Err(ThreadError::UnknownThread {
            name: target.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_threading_block_requires_std() {
        let blocks = [
            ThreadBlock::Spawn {
                name: "w".to_string(),
            },
            ThreadBlock::Join { group: vec![] },
            ThreadBlock::Mutex,
            ThreadBlock::Barrier { participants: 2 },
        ];
        for block in &blocks {
            assert!(requires_std(block));
        }
    }

    #[test]
    fn barrier_always_carries_a_deadlock_warning() {
        assert!(barrier_warning(1).contains("deadlock"));
        assert!(barrier_warning(8).contains("deadlock"));
    }

    #[test]
    fn mismatched_barrier_participation_is_refused() {
        assert_eq!(check_barrier(4, 4), Ok(()));
        assert_eq!(
            check_barrier(4, 3),
            Err(ThreadError::BarrierMismatch {
                declared: 4,
                arrived: 3
            })
        );
    }

    #[test]
    fn join_is_refused_for_an_unknown_thread() {
        let group = vec!["w1".to_string(), "w2".to_string()];
        assert_eq!(check_join(&group, "w1"), Ok(()));
        assert_eq!(
            check_join(&group, "w9"),
            Err(ThreadError::UnknownThread {
                name: "w9".to_string()
            })
        );
    }
}
