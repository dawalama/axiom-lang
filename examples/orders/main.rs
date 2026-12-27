// Replay one self-contained order. No external effects.
use order::{open_order_checked, update_checked, Event};

fn main() {
    let mut args = std::env::args().skip(1);
    let mut order = open_order_checked(args.next().unwrap().parse().unwrap()).unwrap();
    println!("{:?} {} {}", order.phase, order.refunded, order.revision);
    while let Some(tag) = args.next() {
        let event = match tag.as_str() {
            "Reserve" => Event::Reserve,
            "Capture" => Event::Capture,
            "Ship" => Event::Ship,
            "Cancel" => Event::Cancel,
            "Refund" => Event::Refund,
            _ => panic!("unknown action"),
        };
        let amount = args.next().unwrap().parse().unwrap();
        let expected = args.next().unwrap().parse().unwrap();
        order = update_checked(order, event, amount, expected).unwrap();
        println!("{:?} {} {}", order.phase, order.refunded, order.revision);
    }
}
