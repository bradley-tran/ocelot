use tokio::runtime::Runtime;
use tokio::time::Instant as Clock;

use super::*;

const SOON: Duration = Duration::from_millis(300);

/// How long something takes.
async fn time<T>(work: impl Future<Output = T>) -> Duration {
    let start = Clock::now();
    work.await;
    start.elapsed()
}

#[test]
fn pictures_wait_for_what_is_urgent() {
    Runtime::new().unwrap().block_on(async {
        let line = Arc::new(Line::default());
        assert!(time(line.is_free()).await < SOON);
        let guards = [line.hurry(), line.hurry()];
        assert!(timeout(SOON, line.is_free()).await.is_err());
        let end = async {
            for guard in guards {
                sleep(SOON).await;
                drop(guard);
            }
        };
        let (waited, ()) = tokio::join!(time(line.is_free()), end);
        assert!(waited >= SOON * 2 && waited < SOON * 3, "{waited:?}");
    });
}

#[test]
fn pictures_do_not_wait_for_slow_servers() {
    Runtime::new().unwrap().block_on(async {
        let line = Arc::new(Line::default());
        let turn = Turn {
            server: Arc::default(),
            urgent: Some(line.hurry()),
            _place: None,
        };
        // Something arrives for a while, and then nothing more.
        let news = async {
            for _ in 0..3 {
                turn.hear(SOON * 4, sleep(SOON)).await;
            }
        };
        let (waited, ()) = tokio::join!(time(line.is_free()), news);
        let expected = SOON * 3 + Duration::from_secs(1);
        assert!(
            waited >= expected - SOON / 2 && waited < expected + SOON * 2,
            "{waited:?}"
        );
    });
}

#[test]
fn only_servers_that_send_nothing_take_too_long() {
    let turn = |server: &Arc<Moment>| Turn {
        server: server.clone(),
        urgent: None,
        _place: None,
    };
    Runtime::new().unwrap().block_on(async {
        let server = Arc::default();
        let (slow, other) = (turn(&server), turn(&server));
        let news = async {
            for _ in 0..5 {
                other.hear(SOON * 2, sleep(SOON / 2)).await;
            }
        };
        // The server is busy with something else for longer than it may be silent.
        let work = async {
            sleep(SOON * 3).await;
            7
        };
        let (heard, ()) = tokio::join!(slow.hear(SOON * 2, work), news);
        assert_eq!(heard, Some(7));
        let forever = std::future::pending::<()>();
        let waited = time(async { assert_eq!(slow.hear(SOON, forever).await, None) }).await;
        assert!(waited >= SOON && waited < SOON * 3, "{waited:?}");
        // Another server does not count.
        let nothing = turn(&Arc::default());
        assert_eq!(nothing.hear(SOON, sleep(SOON * 2)).await, None);
    });
}

#[test]
fn there_are_more_pictures_at_a_time_if_they_arrive_quickly() {
    Runtime::new().unwrap().block_on(async {
        let pictures = Arc::new(Pictures::default());
        let load = |time: u64| {
            let pictures = pictures.clone();
            async move {
                let mut place = pictures.place().await.unwrap().take();
                place.start -= Duration::from_millis(time);
            }
        };
        let free = || pictures.places.available_permits();
        assert_eq!(free(), 6);
        load(100).await;
        assert_eq!(free(), 7);
        load(600).await;
        assert_eq!(free(), 7);
        for _ in 0..3 {
            load(2000).await;
        }
        assert_eq!(free(), 6);
        for _ in 0..50 {
            load(0).await;
        }
        assert_eq!(free(), 32);
        // Waiting for something else says nothing about the server.
        let waiting = pictures.clone().place().await.unwrap();
        sleep(Duration::from_millis(1100)).await;
        drop(waiting.take());
        assert_eq!(free(), 32);
    });
}
