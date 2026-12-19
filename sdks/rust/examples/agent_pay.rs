use tollway_sdk::challenge;

fn main() {
    let www_authenticate = r#"x402 amount="1000000", asset="USDC:GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN", payTo="GB7TAYRUZGE6TVT7NHP5SMIZRNQA6PLM423EYISAOAP3MKYIQMVYP2JO", network="stellar:testnet", resource="https://api.example.com/quotes/latest""#;
    let challenges = challenge::parse_402(www_authenticate).expect("parse challenge");
    let chosen = challenge::choose(&challenges, &["x402"], Some(&challenges[0])).expect("choose");
    println!("selected payment option: {:?}", chosen);
}
