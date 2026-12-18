//! Runnable actix-web example: charge for one route.
//!
//! `cargo run --example actix_charge --features actix`
//!
//! The gate answers 402 with `PAYMENT-REQUIRED` on `/premium` and admits a
//! request that carries a verified `TOLLWAY-RECEIPT`.

#[cfg(feature = "actix")]
fn main() {
    use actix_web::{web, App, HttpResponse, HttpServer};
    use tollway_sdk::actix::{GateConfig, TollwayGate, VerifiedReceipt};
    use tollway_sdk::keyset::KeySet;
    use tollway_sdk::policy::Policy;
    use tollway_sdk::x402::ApprovedOffer;

    let approved = ApprovedOffer {
        asset: "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA".into(),
        pay_to: "GPAYEESKFIBHLLNBWMG6YXZIJPUKETNUEPAUU5DGKUHX5F5V5NXHSXDM".into(),
        network: "stellar:testnet".into(),
        max_amount: 10_000_000,
    };
    let keys = KeySet::new();
    let policy = Policy::load_str(r#"{"policyVersion":1,"budgets":{"daily":"100000000","timezone":"UTC"}}"#)
        .expect("policy");
    let gate = GateConfig::single("/premium", approved, keys, policy);

    HttpServer::new(move || {
        App::new()
            .wrap(TollwayGate::new(gate.clone()))
            .route(
                "/premium",
                web::get().to(|req: actix_web::HttpRequest| {
                    let receipt = req.extensions().get::<VerifiedReceipt>().cloned();
                    async move {
                        match receipt {
                            Some(VerifiedReceipt(body)) => HttpResponse::Ok().json(body),
                            None => HttpResponse::Ok().body("unpaid path (should be gated)"),
                        }
                    }
                }),
            )
    })
    .bind(("127.0.0.1", 8080))
    .expect("bind")
    .run()
    .await
    .expect("server");
}

#[cfg(not(feature = "actix"))]
fn main() {
    eprintln!("enable the actix feature: cargo run --example actix_charge --features actix");
}
