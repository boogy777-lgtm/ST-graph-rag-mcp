use std::{collections::HashMap, num::NonZeroUsize, time::Instant};

use lsp_server::{Notification, ReqQueue, Request, RequestId, Response, ResponseError};
use serde_json::{Value, json};
use thiserror::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AnalyzerGeneration(pub u64);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RequestKey {
    pub generation: AnalyzerGeneration,
    pub id: RequestId,
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum AdmissionError {
    #[error("LSP request owner is closed")]
    Closed,
    #[error("LSP pending request capacity reached")]
    Capacity,
    #[error("LSP request ID space exhausted; restart the analyzer generation")]
    IdSpaceExhausted,
    #[error("duplicate incoming LSP request ID")]
    DuplicateIncomingId,
    #[error("message belongs to a retired LSP generation")]
    StaleGeneration,
}

#[derive(Debug)]
pub enum RequestOutcome {
    Reply(Result<Value, ResponseError>),
    TimedOut,
    Cancelled,
    Closed,
}

#[derive(Debug)]
pub struct CompletedRequest<T> {
    pub key: RequestKey,
    pub data: T,
    pub outcome: RequestOutcome,
}

#[derive(Debug)]
pub struct RejectedRequest<T> {
    pub reason: AdmissionError,
    pub data: T,
}

impl<T> CompletedRequest<T> {
    pub fn cancellation_notification(&self) -> Option<Notification> {
        matches!(
            self.outcome,
            RequestOutcome::TimedOut | RequestOutcome::Cancelled
        )
        .then(|| Notification {
            method: "$/cancelRequest".to_owned(),
            params: json!({"id": self.key.id}),
        })
    }
}

pub struct RequestBook<T> {
    generation: AnalyzerGeneration,
    queue: ReqQueue<(), T>,
    deadlines: HashMap<RequestId, Instant>,
    incoming_count: usize,
    outgoing_capacity: NonZeroUsize,
    incoming_capacity: NonZeroUsize,
    issued_requests: u64,
    closed: bool,
}

impl<T> RequestBook<T> {
    pub fn new(
        generation: AnalyzerGeneration,
        outgoing_capacity: NonZeroUsize,
        incoming_capacity: NonZeroUsize,
    ) -> Self {
        Self {
            generation,
            queue: ReqQueue::default(),
            deadlines: HashMap::new(),
            incoming_count: 0,
            outgoing_capacity,
            incoming_capacity,
            issued_requests: 0,
            closed: false,
        }
    }

    pub fn register(
        &mut self,
        method: String,
        params: Value,
        deadline: Instant,
        data: T,
    ) -> Result<(RequestKey, Request), RejectedRequest<T>> {
        let rejection = if self.closed {
            Some(AdmissionError::Closed)
        } else if self.deadlines.len() >= self.outgoing_capacity.get() {
            Some(AdmissionError::Capacity)
        } else if self.issued_requests >= i32::MAX as u64 {
            Some(AdmissionError::IdSpaceExhausted)
        } else {
            None
        };
        if let Some(reason) = rejection {
            return Err(RejectedRequest { reason, data });
        }
        let request = self.queue.outgoing.register(method, params, data);
        self.issued_requests += 1;
        self.deadlines.insert(request.id.clone(), deadline);
        let key = RequestKey {
            generation: self.generation,
            id: request.id.clone(),
        };
        Ok((key, request))
    }

    pub fn complete(
        &mut self,
        generation: AnalyzerGeneration,
        response: Response,
        now: Instant,
    ) -> Option<CompletedRequest<T>> {
        if generation != self.generation {
            return None;
        }
        let deadline = self.deadlines.remove(&response.id)?;
        let data = self.queue.outgoing.complete(response.id.clone())?;
        Some(CompletedRequest {
            key: RequestKey {
                generation,
                id: response.id,
            },
            data,
            outcome: if now >= deadline {
                RequestOutcome::TimedOut
            } else {
                RequestOutcome::Reply(response.response_result)
            },
        })
    }

    pub fn cancel(&mut self, key: &RequestKey) -> Option<CompletedRequest<T>> {
        if key.generation != self.generation {
            return None;
        }
        self.remove(&key.id, RequestOutcome::Cancelled)
    }

    pub fn expire(&mut self, now: Instant) -> Vec<CompletedRequest<T>> {
        let expired: Vec<_> = self
            .deadlines
            .iter()
            .filter(|(_, deadline)| now >= **deadline)
            .map(|(id, _)| id.clone())
            .collect();
        expired
            .iter()
            .filter_map(|id| self.remove(id, RequestOutcome::TimedOut))
            .collect()
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.deadlines.values().min().copied()
    }

    pub fn pending_count(&self) -> usize {
        self.deadlines.len()
    }

    pub fn incoming_count(&self) -> usize {
        self.incoming_count
    }

    pub fn accept_incoming(
        &mut self,
        generation: AnalyzerGeneration,
        id: RequestId,
    ) -> Result<(), AdmissionError> {
        if self.closed {
            return Err(AdmissionError::Closed);
        }
        if generation != self.generation {
            return Err(AdmissionError::StaleGeneration);
        }
        if !self.queue.incoming.is_completed(&id) {
            return Err(AdmissionError::DuplicateIncomingId);
        }
        if self.incoming_count >= self.incoming_capacity.get() {
            return Err(AdmissionError::Capacity);
        }
        self.queue.incoming.register(id, ());
        self.incoming_count += 1;
        Ok(())
    }

    pub fn finish_incoming(&mut self, generation: AnalyzerGeneration, id: &RequestId) -> bool {
        if generation != self.generation || self.queue.incoming.complete(id).is_none() {
            return false;
        }
        self.incoming_count -= 1;
        true
    }

    pub fn cancel_incoming(
        &mut self,
        generation: AnalyzerGeneration,
        id: RequestId,
    ) -> Option<Response> {
        if generation != self.generation {
            return None;
        }
        let response = self.queue.incoming.cancel(id)?;
        self.incoming_count -= 1;
        Some(response)
    }

    pub fn close(&mut self) -> Vec<CompletedRequest<T>> {
        self.closed = true;
        let ids: Vec<_> = self.deadlines.keys().cloned().collect();
        let completed = ids
            .iter()
            .filter_map(|id| self.remove(id, RequestOutcome::Closed))
            .collect();
        self.queue = ReqQueue::default();
        self.incoming_count = 0;
        completed
    }

    fn remove(&mut self, id: &RequestId, outcome: RequestOutcome) -> Option<CompletedRequest<T>> {
        self.deadlines.remove(id)?;
        let data = self.queue.outgoing.complete(id.clone())?;
        Some(CompletedRequest {
            key: RequestKey {
                generation: self.generation,
                id: id.clone(),
            },
            data,
            outcome,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_before_the_library_counter_can_overflow() {
        let mut book = RequestBook::new(
            AnalyzerGeneration(1),
            NonZeroUsize::new(1).unwrap(),
            NonZeroUsize::new(1).unwrap(),
        );
        book.issued_requests = i32::MAX as u64;
        assert_eq!(
            book.register("test".into(), Value::Null, Instant::now(), ())
                .unwrap_err()
                .reason,
            AdmissionError::IdSpaceExhausted
        );
        assert_eq!(book.pending_count(), 0);
    }
}
