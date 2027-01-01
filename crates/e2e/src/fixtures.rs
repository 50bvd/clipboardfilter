//! Fake secrets, in several parts so that secret scanners do not report them.

pub const GITHUB: &str = concat!("gh", "p_", "abcdefghijklmnopqrstuvwxyz0123456789AB");
pub const OPENAI: &str = concat!("sk-", "proj-", "abcdefghijklmnopqrstuvwxyz0123456789ABCD");
pub const PASSWORD: &str = concat!("hun", "ter2");

pub fn sample() -> String {
    [
        "Config dump for prod:",
        &format!("OPENAI_API_KEY={OPENAI}"),
        concat!("export AWS_ACCESS_KEY_ID=", "AK", "IA", "IOSFODNN7EXAMPLE"),
        &format!("github: {GITHUB}"),
        &format!("db: postgres{}admin:{PASSWORD}@db.internal:5432/app", "://"),
        "Contact: jane.doe@example.com, +33 6 12 34 56 78",
        "IBAN FR7630006000011234567890189 BIC BNPAFRPPXXX",
        "Card 4111111111111111 exp 12/29 cvv 123",
        "Server 192.168.10.42 mac 00:1A:2B:3C:4D:5E",
        "Path C:\\Users\\jane\\secrets.txt and /home/jane/.ssh/id_rsa",
        "Lorem ipsum dolor sit amet, consectetur adipiscing elit.",
    ]
    .join("\n")
}
