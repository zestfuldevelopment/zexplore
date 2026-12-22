//! Behaviour check for `Persistence::with_replay_page_size`.
#![cfg(feature = "persistence-in-memory")]

use std::{
    num::NonZeroUsize,
    sync::{Arc, Mutex},
    time::Duration,
};
use tellus::{
    ActorContext, ActorSystem, AppendError, Cbor, Effect, EncodedEvent, EventSourced, EventStore,
    InMemoryStore, Incoming, Nothing, Persistence, PersistenceId, ReplyTo, SchemaVersion, SeqNo,
    StoredEvent, Unstashed, Untimed, Versioned,
};

const TIMEOUT: Duration = Duration::from_secs(10);

/// Records the limit of every read.
#[derive(Debug, Clone, Default)]
struct Recording {
    inner: InMemoryStore,
    limits: Arc<Mutex<Vec<usize>>>,
}

impl Recording {
    fn take_limits(&self) -> Vec<usize> {
        std::mem::take(&mut *self.limits.lock().unwrap())
    }
}

impl EventStore for Recording {
    type Error = <InMemoryStore as EventStore>::Error;

    async fn append(
        &self,
        id: &PersistenceId,
        next_seq_no: SeqNo,
        events: Vec<EncodedEvent>,
    ) -> Result<(), AppendError<Self::Error>> {
        self.inner.append(id, next_seq_no, events).await
    }

    async fn read(
        &self,
        id: &PersistenceId,
        from_seq_no: SeqNo,
        limit: NonZeroUsize,
    ) -> Result<Vec<StoredEvent>, Self::Error> {
        self.limits.lock().unwrap().push(limit.get());
        self.inner.read(id, from_seq_no, limit).await
    }
}

struct Counter;

#[derive(serde::Serialize, serde::Deserialize)]
struct Added(u64);

impl Versioned for Added {
    const MANIFEST: &'static str = "added";
    const VERSION: SchemaVersion = SchemaVersion::new(1);
}

enum Command {
    Add(u64),
    Total(ReplyTo<u64>),
}

impl EventSourced for Counter {
    type Command = Command;
    type Event = Added;
    type State = u64;
    type Snapshot = Nothing;
    type Error = !;
    type Timers = Untimed;
    type Stash = Unstashed;

    fn persistence_id(&self) -> PersistenceId {
        PersistenceId::new("counter", "one").expect("the segments are valid")
    }

    fn init(&self) -> Result<Self::State, Self::Error> {
        Ok(0)
    }

    fn init_from_snapshot(&self, snapshot: Self::Snapshot) -> Result<Self::State, Self::Error> {
        match snapshot {}
    }

    fn handle(
        &self,
        _: &ActorContext<Self::Command>,
        incoming: Incoming<Self::Command>,
        state: &Self::State,
    ) -> Result<Effect<Self>, Self::Error> {
        let Incoming::Message(command) = incoming else {
            unreachable!("nothing is watched")
        };
        match command {
            Command::Add(n) => Ok(Effect::persist(Added(n))),
            Command::Total(reply_to) => {
                let total = *state;
                Ok(Effect::none().then(move |_| reply_to.reply(total)))
            }
        }
    }

    fn apply(&self, state: Self::State, Added(n): Self::Event) -> Self::State {
        state + n
    }
}

/// Spawns the counter over the wiring, returns its total and stops the system.
async fn total<E>(persistence: Persistence<E>) -> u64
where
    E: EventStore + Send + Sync + 'static,
{
    let system = ActorSystem::event_sourced(Counter, persistence);
    let total = system
        .root()
        .ask(TIMEOUT, Command::Total)
        .await
        .expect("the counter replies");
    system.stop();
    system.terminated().await.expect("the system terminates");
    total
}

/// Stores the events 1..=count.
async fn seeded(count: u64) -> Recording {
    let store = Recording::default();
    let system = ActorSystem::event_sourced(Counter, Persistence::new(store.clone()));
    for n in 1..=count {
        system.root().tell(Command::Add(n));
    }
    let sum = system
        .root()
        .ask(TIMEOUT, Command::Total)
        .await
        .expect("the counter replies");
    assert_eq!(sum, count * (count + 1) / 2);
    system.stop();
    system.terminated().await.expect("the system terminates");
    store.take_limits();
    store
}

fn size(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}

#[tokio::test]
async fn the_default_page_size_is_unchanged() {
    let store = seeded(10).await;
    assert_eq!(total(Persistence::new(store.clone())).await, 55);
    assert_eq!(store.take_limits(), [512]);
}

#[tokio::test]
async fn recovery_reads_in_pages_of_the_configured_size() {
    let store = seeded(10).await;
    let persistence = Persistence::new(store.clone()).with_replay_page_size(size(4));
    assert_eq!(total(persistence).await, 55);
    assert_eq!(store.take_limits(), [4, 4, 4]);
}

#[tokio::test]
async fn a_full_last_page_needs_one_more_read() {
    let store = seeded(8).await;
    let persistence = Persistence::new(store.clone()).with_replay_page_size(size(4));
    assert_eq!(total(persistence).await, 36);
    assert_eq!(store.take_limits(), [4, 4, 4]);
}

#[tokio::test]
async fn a_page_size_of_one_works() {
    let store = seeded(3).await;
    let persistence = Persistence::new(store.clone()).with_replay_page_size(size(1));
    assert_eq!(total(persistence).await, 6);
    assert_eq!(store.take_limits(), [1, 1, 1, 1]);
}

#[tokio::test]
async fn sizes_above_the_default_are_honoured() {
    let store = seeded(3).await;
    let persistence = Persistence::new(store.clone()).with_replay_page_size(size(1000));
    assert_eq!(total(persistence).await, 6);
    assert_eq!(store.take_limits(), [1000]);
}

#[tokio::test]
async fn the_other_builders_keep_the_page_size() {
    let store = seeded(5).await;
    let persistence = Persistence::new(store.clone())
        .with_replay_page_size(size(2))
        .with_codec(Cbor)
        .with_timeout(Duration::from_secs(5))
        .expect("a nonzero timeout");
    assert_eq!(total(persistence).await, 15);
    assert_eq!(store.take_limits(), [2, 2, 2]);

    let snapshots = InMemoryStore::default();
    let persistence = Persistence::new(store.clone())
        .with_replay_page_size(size(3))
        .with_snapshot_store(snapshots);
    let system = ActorSystem::event_sourced(Counter, persistence);
    let sum = system
        .root()
        .ask(TIMEOUT, Command::Total)
        .await
        .expect("the counter replies");
    assert_eq!(sum, 15);
    system.stop();
    system.terminated().await.expect("the system terminates");
    assert_eq!(store.take_limits(), [3, 3]);
}
