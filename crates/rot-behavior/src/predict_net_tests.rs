use super::*;
use crate::net_predict::InputValue;

fn input(value: f32) -> Arc<PredictInput> {
    Arc::new(PredictInput(vec![(0, InputValue::Axis(value))]))
}

fn inputs(count: usize) -> Vec<Arc<PredictInput>> {
    vec![input(1.0); count]
}

fn at(x: f32) -> Arc<PredictState> {
    Arc::new(PredictState::at([x, 0.0, 0.0], [0.0; 3]))
}

#[test]
fn a_flood_of_inputs_runs_no_more_than_the_hosts_own_clock_allows() {
    let mut stream = Stream::new(2);
    let mut ran = 0;
    let mut number = 0;
    for tick in 1..=600_u32 {
        for _ in 0..20 {
            number += 16;
            stream.take(number, &inputs(16));
        }
        ran += stream.due().len() as u32;
        assert!(ran <= tick + ALLOWANCE, "{ran} in {tick} ticks");
        assert!(stream.queue.len() <= QUEUE);
    }
    // One that first sends nothing for long gets the allowance, no more.
    let mut stream = Stream::new(2);
    for _ in 0..600 {
        assert!(stream.due().is_empty());
    }
    let (mut ran, mut number) = (0, 0);
    for _ in 0..60 {
        number += 16;
        stream.take(number, &inputs(16));
        ran += stream.due().len() as u32;
    }
    assert_eq!(ran, 60 + ALLOWANCE - 1);
}

#[test]
fn inputs_run_once_and_in_order_whatever_arrives() {
    let mut stream = Stream::new(2);
    let numbered =
        |from: u64, to: u64| -> Vec<_> { (from..=to).map(|n| input(n as f32)).collect() };
    let mut ran = Vec::new();
    let mut tick = |stream: &mut Stream| {
        for input in stream.due() {
            let InputValue::Axis(value) = input.0[0].1 else {
                unreachable!()
            };
            ran.push(value as u64);
        }
    };
    // The second message overtakes the first, and one comes twice.
    stream.take(6, &numbered(2, 6));
    stream.take(4, &numbered(1, 4));
    stream.take(6, &numbered(2, 6));
    for _ in 0..4 {
        tick(&mut stream);
    }
    // Late copies of what ran do nothing.
    stream.take(4, &numbered(1, 4));
    // 7 to 9 are lost for good: the host goes on without them.
    stream.take(12, &numbered(10, 12));
    for _ in 0..8 {
        tick(&mut stream);
    }
    stream.take(9, &numbered(7, 9));
    tick(&mut stream);
    assert_eq!(stream.used(), 12);
    // Too far ahead, before the first and no input at all.
    stream.take(12 + AHEAD + 1, &numbered(1, 1));
    stream.take(u64::MAX, &numbered(1, 3));
    stream.take(0, &numbered(1, 1));
    stream.take(3, &numbered(1, 16));
    stream.take(20, &[]);
    assert!(stream.queue.is_empty());
    tick(&mut stream);
    assert_eq!(ran, [1, 2, 3, 4, 5, 6, 10, 11, 12]);
}

#[test]
fn inputs_that_piled_up_are_worked_off_two_a_tick() {
    let mut stream = Stream::new(2);
    for _ in 0..12 {
        stream.due();
    }
    stream.take(12, &inputs(12));
    let runs: Vec<_> = (0..12).map(|_| stream.due().len()).collect();
    assert_eq!(runs, [2, 2, 2, 1, 1, 1, 1, 1, 1, 0, 0, 0]);
}

#[test]
fn what_the_host_cannot_catch_up_with_is_passed_over_after_a_second() {
    let mut stream = Stream::new(2);
    let mut number = 0;
    // The host stops for 18 ticks, five times, and the player goes on.
    for stall in 1..=5 {
        for _ in 0..18 {
            number += 1;
            stream.take(number, &inputs(1));
        }
        let mut most = 0;
        for tick in 0..=BEHIND {
            number += 1;
            stream.take(number, &inputs(1));
            most = stream.due().len().max(most);
            if tick < BEHIND - 1 {
                assert_eq!(stream.queue.len(), 18, "stall {stall}, tick {tick}");
            }
        }
        assert_eq!(most, 1, "it never runs more than its clock allows");
        assert_eq!(stream.queue.len(), WAITING);
        // What was passed over counts as used, so it is not waited for.
        assert_eq!(stream.used(), number - WAITING as u64);
        while stream.queue.pop_first().is_some() {}
        stream.last = Some(number);
    }
}

#[test]
fn the_host_answers_when_something_changed_and_once_a_second() {
    let mut stream = Stream::new(2);
    let still = at(0.0);
    let answers: Vec<u64> = (1..=130)
        .filter(|&now| stream.answers(now, 3, &still))
        .collect();
    assert_eq!(answers, [1, 61, 121]);
    stream.take(1, &inputs(1));
    stream.due();
    assert!(stream.answers(131, 3, &still), "a new number");
    assert!(!stream.answers(132, 3, &at(1.0)), "not before the interval");
    assert!(stream.answers(134, 3, &at(1.0)), "a push");
}

fn walked(own: &mut Own, ticks: usize) {
    for _ in 0..ticks {
        let x = own.state().translation[0] + 0.1;
        own.push(Record {
            input: input(1.0),
            outside: None,
            state: at(x),
        });
    }
}

#[test]
fn an_answer_that_agrees_is_forgotten_and_one_that_differs_runs_the_rest_again() {
    let mut own = Own::new(at(0.0), 40);
    walked(&mut own, 10);
    assert_eq!(own.newest(), 50);
    let answer = |tick, used, x| Answer {
        tick,
        used,
        state: at(x),
    };
    own.hear(answer(5, 43, 0.3001));
    assert!(own.settle().is_none());
    assert_eq!((own.newest(), own.records.len()), (50, 7));
    // An older answer, and none.
    own.hear(answer(4, 45, 9.0));
    assert!(own.waiting.is_none() && own.settle().is_none());
    // The newer of two that wait counts.
    own.hear(answer(10, 44, 9.0));
    own.hear(answer(11, 46, 2.0));
    own.hear(answer(10, 45, 9.0));
    let again = own.settle().unwrap();
    assert_eq!(again.len(), 4);
    assert_eq!((own.newest(), own.state().translation[0]), (46, 2.0));
    // A push the host saw after no new input counts as well.
    own.hear(answer(12, 46, 3.0));
    assert!(own.settle().unwrap().is_empty());
    assert_eq!(own.state().translation[0], 3.0);
    // The host knows of more inputs than this game: it counts on from there.
    walked(&mut own, 5);
    own.hear(answer(13, 900, 4.0));
    assert!(own.settle().unwrap().is_empty());
    assert_eq!((own.newest(), own.state().translation[0]), (900, 4.0));
}

#[test]
fn a_game_without_answers_stops_and_sends_its_last_inputs_again() {
    let mut own = Own::new(at(0.0), 0);
    let mut ticks = 0;
    while own.has_room() {
        walked(&mut own, 1);
        ticks += 1;
    }
    assert_eq!(ticks, HISTORY);
    assert!((HISTORY as u64) < AHEAD);
    assert_eq!(own.tail(9).len(), 9);
    own.hear(Answer {
        tick: 1,
        used: 100,
        state: at(10.0),
    });
    assert!(own.settle().is_none(), "100 steps of 0.1");
    assert!(own.has_room());
}

#[test]
fn a_correction_glides_without_a_step_and_a_long_one_jumps() {
    let place = |x: f32, turn: f32| ([x, 1.0, 0.0], [0.0, turn, 0.0]);
    let mut glide = Glide::corrected(None, place(1.0, 0.5), place(0.0, 0.0));
    let mut shown = Vec::new();
    while let Some(now) = glide {
        let (at, left) = now.step(place(0.0, 0.0));
        shown.push((at.0[0], at.1[1]));
        glide = left;
    }
    assert_eq!(shown.len(), GLIDE_TICKS as usize);
    assert!((shown[0].0 - 1.0).abs() < 1.0e-5 && (shown[0].1 - 0.5).abs() < 1.0e-5);
    for pair in shown.windows(2) {
        assert!(
            (pair[0].0 - pair[1].0 - 1.0 / 9.0).abs() < 1.0e-5,
            "{shown:?}"
        );
        assert!(
            (pair[0].1 - pair[1].1 - 0.5 / 9.0).abs() < 1.0e-4,
            "{shown:?}"
        );
    }
    // One correction during another starts from where the picture is.
    let first = Glide::corrected(None, place(1.0, 0.0), place(0.0, 0.0)).unwrap();
    let left = first.step(place(0.0, 0.0)).1;
    let second = Glide::corrected(left, place(0.0, 0.0), place(0.5, 0.0)).unwrap();
    let picture = second.step(place(0.5, 0.0)).0;
    assert!((picture.0[0] - 8.0 / 9.0).abs() < 1.0e-5);
    assert!(Glide::corrected(None, place(3.1, 0.0), place(0.0, 0.0)).is_none());
}

#[test]
fn after_a_break_only_new_inputs_run() {
    let mut stream = Stream::new(2);
    stream.play(1);
    stream.take(8, &inputs(8));
    assert_eq!(stream.due().len(), 1);
    assert!(stream.answers(1, 3, &at(0.0)));
    stream.play(2);
    assert_eq!(stream.queue.len(), 7);
    stream.play(4);
    assert!(stream.queue.is_empty());
    assert!(stream.answers(4, 3, &at(0.0)), "an answer at once");
    // What ran before the break stays old.
    stream.take(1, &inputs(1));
    assert!(stream.due().is_empty());
}
