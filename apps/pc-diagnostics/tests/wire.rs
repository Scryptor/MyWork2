#![allow(clippy::unwrap_used, clippy::expect_used)]
use pcd::{
    Baseline, Order, Stage, Uuid,
    delivery::{ReceiptStatus, wire::*},
};

fn descriptor() -> Descriptor {
    Descriptor {
        key: Baseline {
            report_id: Uuid::new_v4(),
            revision: 2,
        },
        sha256: [178; 32],
        target_order: Order::Barcode("ДЕМО-000019".into()),
        stage: Stage::Before,
    }
}

#[test]
fn length_prefix_is_bounded_and_only_the_expected_binary_tail_is_allowed() {
    let s = Submission {
        offer: Offer::current(),
        report: descriptor(),
        size: 4,
    };
    let mut buffer = s.prefix().unwrap();
    let prefix_size = buffer.len();
    assert!(prefix_size <= 4 + MAX_METADATA);
    let bytes = [255, 0, 13, 10];
    buffer.extend_from_slice(&bytes);
    let (meta, tail) = unpack(&buffer).unwrap();
    assert_eq!(meta, s);
    assert_eq!(tail, bytes);
    for size in 0..buffer.len() {
        assert!(unpack(&buffer[..size]).is_err());
    }
    buffer.push(0);
    assert!(unpack(&buffer).is_err());
    buffer[..4].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(unpack(&buffer).is_err());
    let mut wrong = s;
    wrong.size = 0;
    assert!(wrong.prefix().is_err());
    wrong.size = pcd::report::MAX_ARCHIVE_BYTES as u64 + 1;
    assert!(wrong.prefix().is_err());
    wrong.size = 4;
    wrong.offer.protocol += 1;
    assert_eq!(wrong.prefix(), Err(Rejection::Version));
}
#[test]
fn offer_grant_and_status_cannot_be_substituted_for_each_other() {
    let offer = Offer::current();
    let grant = Grant {
        offer,
        id: Uuid::new_v4(),
    };
    assert!(grant.valid());
    assert!(
        !Grant {
            offer,
            id: Uuid::nil()
        }
        .valid()
    );
    let descriptor = descriptor();
    let reply = Reply {
        offer,
        id: Uuid::new_v4(),
        report: descriptor.clone(),
        status: ReceiptStatus::PendingReview,
    };
    let proof = reply.proof();
    let json = serde_json::to_vec(&proof).unwrap();
    assert_eq!(serde_json::from_slice::<Proof>(&json).unwrap(), proof);
    assert!(serde_json::from_slice::<Reply>(&json).is_err());
    for x in [
        serde_json::to_vec(&reply).unwrap(),
        serde_json::to_vec(&grant).unwrap(),
        serde_json::to_vec(&offer).unwrap(),
    ] {
        assert!(serde_json::from_slice::<Proof>(&x).is_err());
    }
    assert!(proof.valid());
    for order in ["", "  ", "http://example.invalid/", "\n"] {
        let mut d = descriptor.clone();
        d.target_order = Order::Barcode(order.into());
        assert!(!d.valid());
    }
    let mut d = descriptor;
    d.key.revision = u32::MAX;
    assert!(!d.valid());
    assert!(serde_json::from_str::<Offer>(r#"{"protocol":1,"format":1,"admin":true}"#).is_err());
}
