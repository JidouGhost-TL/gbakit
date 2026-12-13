//! Clean-room registry of verified Game Boy Advance save-format definitions.

#![forbid(unsafe_code)]

use std::sync::OnceLock;

use formatkit_core::Result;
use gba_save::SaveDefinition;

struct EmbeddedEntry {
    id: &'static str,
    game_code: &'static str,
    json: &'static str,
}

const REGISTRY: &[EmbeddedEntry] = &[
    EmbeddedEntry {
        id: "1234",
        game_code: "1234",
        json: include_str!("../data/1234.json"),
    },
    EmbeddedEntry {
        id: "a22j",
        game_code: "A22J",
        json: include_str!("../data/a22j.json"),
    },
    EmbeddedEntry {
        id: "a23j",
        game_code: "A23J",
        json: include_str!("../data/a23j.json"),
    },
    EmbeddedEntry {
        id: "a24j",
        game_code: "A24J",
        json: include_str!("../data/a24j.json"),
    },
    EmbeddedEntry {
        id: "a25j",
        game_code: "A25J",
        json: include_str!("../data/a25j.json"),
    },
    EmbeddedEntry {
        id: "a26j",
        game_code: "A26J",
        json: include_str!("../data/a26j.json"),
    },
    EmbeddedEntry {
        id: "a27j",
        game_code: "A27J",
        json: include_str!("../data/a27j.json"),
    },
    EmbeddedEntry {
        id: "a29j",
        game_code: "A29J",
        json: include_str!("../data/a29j.json"),
    },
    EmbeddedEntry {
        id: "a2ae",
        game_code: "A2AE",
        json: include_str!("../data/a2ae.json"),
    },
    EmbeddedEntry {
        id: "a2bj",
        game_code: "A2BJ",
        json: include_str!("../data/a2bj.json"),
    },
    EmbeddedEntry {
        id: "a2ce",
        game_code: "A2CE",
        json: include_str!("../data/a2ce.json"),
    },
    EmbeddedEntry {
        id: "a2cp",
        game_code: "A2CP",
        json: include_str!("../data/a2cp.json"),
    },
    EmbeddedEntry {
        id: "a2de",
        game_code: "A2DE",
        json: include_str!("../data/a2de.json"),
    },
    EmbeddedEntry {
        id: "a2dj",
        game_code: "A2DJ",
        json: include_str!("../data/a2dj.json"),
    },
    EmbeddedEntry {
        id: "a2fe",
        game_code: "A2FE",
        json: include_str!("../data/a2fe.json"),
    },
    EmbeddedEntry {
        id: "a2ge",
        game_code: "A2GE",
        json: include_str!("../data/a2ge.json"),
    },
    EmbeddedEntry {
        id: "a2hj",
        game_code: "A2HJ",
        json: include_str!("../data/a2hj.json"),
    },
    EmbeddedEntry {
        id: "a2ij",
        game_code: "A2IJ",
        json: include_str!("../data/a2ij.json"),
    },
    EmbeddedEntry {
        id: "a2jj",
        game_code: "A2JJ",
        json: include_str!("../data/a2jj.json"),
    },
    EmbeddedEntry {
        id: "a2ke",
        game_code: "A2KE",
        json: include_str!("../data/a2ke.json"),
    },
    EmbeddedEntry {
        id: "a2le",
        game_code: "A2LE",
        json: include_str!("../data/a2le.json"),
    },
    EmbeddedEntry {
        id: "a2me",
        game_code: "A2ME",
        json: include_str!("../data/a2me.json"),
    },
    EmbeddedEntry {
        id: "a2ne",
        game_code: "A2NE",
        json: include_str!("../data/a2ne.json"),
    },
    EmbeddedEntry {
        id: "a2oj",
        game_code: "A2OJ",
        json: include_str!("../data/a2oj.json"),
    },
    EmbeddedEntry {
        id: "a2pj",
        game_code: "A2PJ",
        json: include_str!("../data/a2pj.json"),
    },
    EmbeddedEntry {
        id: "a2qe",
        game_code: "A2QE",
        json: include_str!("../data/a2qe.json"),
    },
    EmbeddedEntry {
        id: "a2re",
        game_code: "A2RE",
        json: include_str!("../data/a2re.json"),
    },
    EmbeddedEntry {
        id: "a2se",
        game_code: "A2SE",
        json: include_str!("../data/a2se.json"),
    },
    EmbeddedEntry {
        id: "a2te",
        game_code: "A2TE",
        json: include_str!("../data/a2te.json"),
    },
    EmbeddedEntry {
        id: "a2uj",
        game_code: "A2UJ",
        json: include_str!("../data/a2uj.json"),
    },
    EmbeddedEntry {
        id: "a2vj",
        game_code: "A2VJ",
        json: include_str!("../data/a2vj.json"),
    },
    EmbeddedEntry {
        id: "a2zj",
        game_code: "A2ZJ",
        json: include_str!("../data/a2zj.json"),
    },
    EmbeddedEntry {
        id: "a39j",
        game_code: "A39J",
        json: include_str!("../data/a39j.json"),
    },
    EmbeddedEntry {
        id: "a3ae",
        game_code: "A3AE",
        json: include_str!("../data/a3ae.json"),
    },
    EmbeddedEntry {
        id: "a3ap",
        game_code: "A3AP",
        json: include_str!("../data/a3ap.json"),
    },
    EmbeddedEntry {
        id: "a3ce",
        game_code: "A3CE",
        json: include_str!("../data/a3ce.json"),
    },
    EmbeddedEntry {
        id: "a3de",
        game_code: "A3DE",
        json: include_str!("../data/a3de.json"),
    },
    EmbeddedEntry {
        id: "a3ej",
        game_code: "A3EJ",
        json: include_str!("../data/a3ej.json"),
    },
    EmbeddedEntry {
        id: "a3gj",
        game_code: "A3GJ",
        json: include_str!("../data/a3gj.json"),
    },
    EmbeddedEntry {
        id: "a3hj",
        game_code: "A3HJ",
        json: include_str!("../data/a3hj.json"),
    },
    EmbeddedEntry {
        id: "a3ij",
        game_code: "A3IJ",
        json: include_str!("../data/a3ij.json"),
    },
    EmbeddedEntry {
        id: "a3jj",
        game_code: "A3JJ",
        json: include_str!("../data/a3jj.json"),
    },
    EmbeddedEntry {
        id: "a3me",
        game_code: "A3ME",
        json: include_str!("../data/a3me.json"),
    },
    EmbeddedEntry {
        id: "a3mp",
        game_code: "A3MP",
        json: include_str!("../data/a3mp.json"),
    },
    EmbeddedEntry {
        id: "a3nj",
        game_code: "A3NJ",
        json: include_str!("../data/a3nj.json"),
    },
    EmbeddedEntry {
        id: "a3oj",
        game_code: "A3OJ",
        json: include_str!("../data/a3oj.json"),
    },
    EmbeddedEntry {
        id: "a3uj",
        game_code: "A3UJ",
        json: include_str!("../data/a3uj.json"),
    },
    EmbeddedEntry {
        id: "a3ve",
        game_code: "A3VE",
        json: include_str!("../data/a3ve.json"),
    },
    EmbeddedEntry {
        id: "a3vp",
        game_code: "A3VP",
        json: include_str!("../data/a3vp.json"),
    },
    EmbeddedEntry {
        id: "a3wj",
        game_code: "A3WJ",
        json: include_str!("../data/a3wj.json"),
    },
    EmbeddedEntry {
        id: "a3xe",
        game_code: "A3XE",
        json: include_str!("../data/a3xe.json"),
    },
    EmbeddedEntry {
        id: "a3ze",
        game_code: "A3ZE",
        json: include_str!("../data/a3ze.json"),
    },
    EmbeddedEntry {
        id: "a4ce",
        game_code: "A4CE",
        json: include_str!("../data/a4ce.json"),
    },
    EmbeddedEntry {
        id: "a4de",
        game_code: "A4DE",
        json: include_str!("../data/a4de.json"),
    },
    EmbeddedEntry {
        id: "a4fe",
        game_code: "A4FE",
        json: include_str!("../data/a4fe.json"),
    },
    EmbeddedEntry {
        id: "a4ge",
        game_code: "A4GE",
        json: include_str!("../data/a4ge.json"),
    },
    EmbeddedEntry {
        id: "a4kj",
        game_code: "A4KJ",
        json: include_str!("../data/a4kj.json"),
    },
    EmbeddedEntry {
        id: "a4lj",
        game_code: "A4LJ",
        json: include_str!("../data/a4lj.json"),
    },
    EmbeddedEntry {
        id: "a4ne",
        game_code: "A4NE",
        json: include_str!("../data/a4ne.json"),
    },
    EmbeddedEntry {
        id: "a4oh",
        game_code: "A4OH",
        json: include_str!("../data/a4oh.json"),
    },
    EmbeddedEntry {
        id: "a4pj",
        game_code: "A4PJ",
        json: include_str!("../data/a4pj.json"),
    },
    EmbeddedEntry {
        id: "a4re",
        game_code: "A4RE",
        json: include_str!("../data/a4re.json"),
    },
    EmbeddedEntry {
        id: "a4sj",
        game_code: "A4SJ",
        json: include_str!("../data/a4sj.json"),
    },
    EmbeddedEntry {
        id: "a4vj",
        game_code: "A4VJ",
        json: include_str!("../data/a4vj.json"),
    },
    EmbeddedEntry {
        id: "a4wj",
        game_code: "A4WJ",
        json: include_str!("../data/a4wj.json"),
    },
    EmbeddedEntry {
        id: "a4xj",
        game_code: "A4XJ",
        json: include_str!("../data/a4xj.json"),
    },
    EmbeddedEntry {
        id: "a52j",
        game_code: "A52J",
        json: include_str!("../data/a52j.json"),
    },
    EmbeddedEntry {
        id: "a53j",
        game_code: "A53J",
        json: include_str!("../data/a53j.json"),
    },
    EmbeddedEntry {
        id: "a54j",
        game_code: "A54J",
        json: include_str!("../data/a54j.json"),
    },
    EmbeddedEntry {
        id: "a56j",
        game_code: "A56J",
        json: include_str!("../data/a56j.json"),
    },
    EmbeddedEntry {
        id: "a57j",
        game_code: "A57J",
        json: include_str!("../data/a57j.json"),
    },
    EmbeddedEntry {
        id: "a59j",
        game_code: "A59J",
        json: include_str!("../data/a59j.json"),
    },
    EmbeddedEntry {
        id: "a5ae",
        game_code: "A5AE",
        json: include_str!("../data/a5ae.json"),
    },
    EmbeddedEntry {
        id: "a5bj",
        game_code: "A5BJ",
        json: include_str!("../data/a5bj.json"),
    },
    EmbeddedEntry {
        id: "a5ce",
        game_code: "A5CE",
        json: include_str!("../data/a5ce.json"),
    },
    EmbeddedEntry {
        id: "a5de",
        game_code: "A5DE",
        json: include_str!("../data/a5de.json"),
    },
    EmbeddedEntry {
        id: "a5gj",
        game_code: "A5GJ",
        json: include_str!("../data/a5gj.json"),
    },
    EmbeddedEntry {
        id: "a5kj",
        game_code: "A5KJ",
        json: include_str!("../data/a5kj.json"),
    },
    EmbeddedEntry {
        id: "a5ne",
        game_code: "A5NE",
        json: include_str!("../data/a5ne.json"),
    },
    EmbeddedEntry {
        id: "a5pj",
        game_code: "A5PJ",
        json: include_str!("../data/a5pj.json"),
    },
    EmbeddedEntry {
        id: "a5qj",
        game_code: "A5QJ",
        json: include_str!("../data/a5qj.json"),
    },
    EmbeddedEntry {
        id: "a5sj",
        game_code: "A5SJ",
        json: include_str!("../data/a5sj.json"),
    },
    EmbeddedEntry {
        id: "a5tj",
        game_code: "A5TJ",
        json: include_str!("../data/a5tj.json"),
    },
    EmbeddedEntry {
        id: "a5ue",
        game_code: "A5UE",
        json: include_str!("../data/a5ue.json"),
    },
    EmbeddedEntry {
        id: "a62e",
        game_code: "A62E",
        json: include_str!("../data/a62e.json"),
    },
    EmbeddedEntry {
        id: "a63j",
        game_code: "A63J",
        json: include_str!("../data/a63j.json"),
    },
    EmbeddedEntry {
        id: "a64j",
        game_code: "A64J",
        json: include_str!("../data/a64j.json"),
    },
    EmbeddedEntry {
        id: "a6be",
        game_code: "A6BE",
        json: include_str!("../data/a6be.json"),
    },
    EmbeddedEntry {
        id: "a6cj",
        game_code: "A6CJ",
        json: include_str!("../data/a6cj.json"),
    },
    EmbeddedEntry {
        id: "a6de",
        game_code: "A6DE",
        json: include_str!("../data/a6de.json"),
    },
    EmbeddedEntry {
        id: "a6gj",
        game_code: "A6GJ",
        json: include_str!("../data/a6gj.json"),
    },
    EmbeddedEntry {
        id: "a6me",
        game_code: "A6ME",
        json: include_str!("../data/a6me.json"),
    },
    EmbeddedEntry {
        id: "a6oe",
        game_code: "A6OE",
        json: include_str!("../data/a6oe.json"),
    },
    EmbeddedEntry {
        id: "a6re",
        game_code: "A6RE",
        json: include_str!("../data/a6re.json"),
    },
    EmbeddedEntry {
        id: "a6sj",
        game_code: "A6SJ",
        json: include_str!("../data/a6sj.json"),
    },
    EmbeddedEntry {
        id: "a6tp",
        game_code: "A6TP",
        json: include_str!("../data/a6tp.json"),
    },
    EmbeddedEntry {
        id: "a73j",
        game_code: "A73J",
        json: include_str!("../data/a73j.json"),
    },
    EmbeddedEntry {
        id: "a7ae",
        game_code: "A7AE",
        json: include_str!("../data/a7ae.json"),
    },
    EmbeddedEntry {
        id: "a7gj",
        game_code: "A7GJ",
        json: include_str!("../data/a7gj.json"),
    },
    EmbeddedEntry {
        id: "a7he",
        game_code: "A7HE",
        json: include_str!("../data/a7he.json"),
    },
    EmbeddedEntry {
        id: "a7ij",
        game_code: "A7IJ",
        json: include_str!("../data/a7ij.json"),
    },
    EmbeddedEntry {
        id: "a7ke",
        game_code: "A7KE",
        json: include_str!("../data/a7ke.json"),
    },
    EmbeddedEntry {
        id: "a7kj",
        game_code: "A7KJ",
        json: include_str!("../data/a7kj.json"),
    },
    EmbeddedEntry {
        id: "a7oe",
        game_code: "A7OE",
        json: include_str!("../data/a7oe.json"),
    },
    EmbeddedEntry {
        id: "a7te",
        game_code: "A7TE",
        json: include_str!("../data/a7te.json"),
    },
    EmbeddedEntry {
        id: "a82j",
        game_code: "A82J",
        json: include_str!("../data/a82j.json"),
    },
    EmbeddedEntry {
        id: "a83j",
        game_code: "A83J",
        json: include_str!("../data/a83j.json"),
    },
    EmbeddedEntry {
        id: "a84e",
        game_code: "A84E",
        json: include_str!("../data/a84e.json"),
    },
    EmbeddedEntry {
        id: "a85j",
        game_code: "A85J",
        json: include_str!("../data/a85j.json"),
    },
    EmbeddedEntry {
        id: "a86j",
        game_code: "A86J",
        json: include_str!("../data/a86j.json"),
    },
    EmbeddedEntry {
        id: "a87j",
        game_code: "A87J",
        json: include_str!("../data/a87j.json"),
    },
    EmbeddedEntry {
        id: "a88e",
        game_code: "A88E",
        json: include_str!("../data/a88e.json"),
    },
    EmbeddedEntry {
        id: "a89e",
        game_code: "A89E",
        json: include_str!("../data/a89e.json"),
    },
    EmbeddedEntry {
        id: "a8be",
        game_code: "A8BE",
        json: include_str!("../data/a8be.json"),
    },
    EmbeddedEntry {
        id: "a8dj",
        game_code: "A8DJ",
        json: include_str!("../data/a8dj.json"),
    },
    EmbeddedEntry {
        id: "a8ej",
        game_code: "A8EJ",
        json: include_str!("../data/a8ej.json"),
    },
    EmbeddedEntry {
        id: "a8gj",
        game_code: "A8GJ",
        json: include_str!("../data/a8gj.json"),
    },
    EmbeddedEntry {
        id: "a8lj",
        game_code: "A8LJ",
        json: include_str!("../data/a8lj.json"),
    },
    EmbeddedEntry {
        id: "a8mj",
        game_code: "A8MJ",
        json: include_str!("../data/a8mj.json"),
    },
    EmbeddedEntry {
        id: "a8nj",
        game_code: "A8NJ",
        json: include_str!("../data/a8nj.json"),
    },
    EmbeddedEntry {
        id: "a8oj",
        game_code: "A8OJ",
        json: include_str!("../data/a8oj.json"),
    },
    EmbeddedEntry {
        id: "a8pj",
        game_code: "A8PJ",
        json: include_str!("../data/a8pj.json"),
    },
    EmbeddedEntry {
        id: "a8rj",
        game_code: "A8RJ",
        json: include_str!("../data/a8rj.json"),
    },
    EmbeddedEntry {
        id: "a8se",
        game_code: "A8SE",
        json: include_str!("../data/a8se.json"),
    },
    EmbeddedEntry {
        id: "a8sp",
        game_code: "A8SP",
        json: include_str!("../data/a8sp.json"),
    },
    EmbeddedEntry {
        id: "a8tj",
        game_code: "A8TJ",
        json: include_str!("../data/a8tj.json"),
    },
    EmbeddedEntry {
        id: "a8vj",
        game_code: "A8VJ",
        json: include_str!("../data/a8vj.json"),
    },
    EmbeddedEntry {
        id: "a8yj",
        game_code: "A8YJ",
        json: include_str!("../data/a8yj.json"),
    },
    EmbeddedEntry {
        id: "a8zj",
        game_code: "A8ZJ",
        json: include_str!("../data/a8zj.json"),
    },
    EmbeddedEntry {
        id: "a9be",
        game_code: "A9BE",
        json: include_str!("../data/a9be.json"),
    },
    EmbeddedEntry {
        id: "a9de",
        game_code: "A9DE",
        json: include_str!("../data/a9de.json"),
    },
    EmbeddedEntry {
        id: "a9hj",
        game_code: "A9HJ",
        json: include_str!("../data/a9hj.json"),
    },
    EmbeddedEntry {
        id: "a9kj",
        game_code: "A9KJ",
        json: include_str!("../data/a9kj.json"),
    },
    EmbeddedEntry {
        id: "a9lj",
        game_code: "A9LJ",
        json: include_str!("../data/a9lj.json"),
    },
    EmbeddedEntry {
        id: "a9me",
        game_code: "A9ME",
        json: include_str!("../data/a9me.json"),
    },
    EmbeddedEntry {
        id: "a9pj",
        game_code: "A9PJ",
        json: include_str!("../data/a9pj.json"),
    },
    EmbeddedEntry {
        id: "a9qj",
        game_code: "A9QJ",
        json: include_str!("../data/a9qj.json"),
    },
    EmbeddedEntry {
        id: "a9sj",
        game_code: "A9SJ",
        json: include_str!("../data/a9sj.json"),
    },
    EmbeddedEntry {
        id: "a9tj",
        game_code: "A9TJ",
        json: include_str!("../data/a9tj.json"),
    },
    EmbeddedEntry {
        id: "aa2e",
        game_code: "AA2E",
        json: include_str!("../data/aa2e.json"),
    },
    EmbeddedEntry {
        id: "aa3e",
        game_code: "AA3E",
        json: include_str!("../data/aa3e.json"),
    },
    EmbeddedEntry {
        id: "aa4j",
        game_code: "AA4J",
        json: include_str!("../data/aa4j.json"),
    },
    EmbeddedEntry {
        id: "aa5j",
        game_code: "AA5J",
        json: include_str!("../data/aa5j.json"),
    },
    EmbeddedEntry {
        id: "aa6e",
        game_code: "AA6E",
        json: include_str!("../data/aa6e.json"),
    },
    EmbeddedEntry {
        id: "aa7e",
        game_code: "AA7E",
        json: include_str!("../data/aa7e.json"),
    },
    EmbeddedEntry {
        id: "aa9e",
        game_code: "AA9E",
        json: include_str!("../data/aa9e.json"),
    },
    EmbeddedEntry {
        id: "aabe",
        game_code: "AABE",
        json: include_str!("../data/aabe.json"),
    },
    EmbeddedEntry {
        id: "aagj",
        game_code: "AAGJ",
        json: include_str!("../data/aagj.json"),
    },
    EmbeddedEntry {
        id: "aaij",
        game_code: "AAIJ",
        json: include_str!("../data/aaij.json"),
    },
    EmbeddedEntry {
        id: "aajj",
        game_code: "AAJJ",
        json: include_str!("../data/aajj.json"),
    },
    EmbeddedEntry {
        id: "aake",
        game_code: "AAKE",
        json: include_str!("../data/aake.json"),
    },
    EmbeddedEntry {
        id: "aalj",
        game_code: "AALJ",
        json: include_str!("../data/aalj.json"),
    },
    EmbeddedEntry {
        id: "aame",
        game_code: "AAME",
        json: include_str!("../data/aame.json"),
    },
    EmbeddedEntry {
        id: "aanj",
        game_code: "AANJ",
        json: include_str!("../data/aanj.json"),
    },
    EmbeddedEntry {
        id: "aaoe",
        game_code: "AAOE",
        json: include_str!("../data/aaoe.json"),
    },
    EmbeddedEntry {
        id: "aapj",
        game_code: "AAPJ",
        json: include_str!("../data/aapj.json"),
    },
    EmbeddedEntry {
        id: "aare",
        game_code: "AARE",
        json: include_str!("../data/aare.json"),
    },
    EmbeddedEntry {
        id: "aasj",
        game_code: "AASJ",
        json: include_str!("../data/aasj.json"),
    },
    EmbeddedEntry {
        id: "aatj",
        game_code: "AATJ",
        json: include_str!("../data/aatj.json"),
    },
    EmbeddedEntry {
        id: "aauj",
        game_code: "AAUJ",
        json: include_str!("../data/aauj.json"),
    },
    EmbeddedEntry {
        id: "aaxj",
        game_code: "AAXJ",
        json: include_str!("../data/aaxj.json"),
    },
    EmbeddedEntry {
        id: "aazj",
        game_code: "AAZJ",
        json: include_str!("../data/aazj.json"),
    },
    EmbeddedEntry {
        id: "ab2e",
        game_code: "AB2E",
        json: include_str!("../data/ab2e.json"),
    },
    EmbeddedEntry {
        id: "ab3e",
        game_code: "AB3E",
        json: include_str!("../data/ab3e.json"),
    },
    EmbeddedEntry {
        id: "ab4e",
        game_code: "AB4E",
        json: include_str!("../data/ab4e.json"),
    },
    EmbeddedEntry {
        id: "ab6p",
        game_code: "AB6P",
        json: include_str!("../data/ab6p.json"),
    },
    EmbeddedEntry {
        id: "ab7j",
        game_code: "AB7J",
        json: include_str!("../data/ab7j.json"),
    },
    EmbeddedEntry {
        id: "ab8j",
        game_code: "AB8J",
        json: include_str!("../data/ab8j.json"),
    },
    EmbeddedEntry {
        id: "ab9e",
        game_code: "AB9E",
        json: include_str!("../data/ab9e.json"),
    },
    EmbeddedEntry {
        id: "abcj",
        game_code: "ABCJ",
        json: include_str!("../data/abcj.json"),
    },
    EmbeddedEntry {
        id: "abde",
        game_code: "ABDE",
        json: include_str!("../data/abde.json"),
    },
    EmbeddedEntry {
        id: "abdp",
        game_code: "ABDP",
        json: include_str!("../data/abdp.json"),
    },
    EmbeddedEntry {
        id: "abee",
        game_code: "ABEE",
        json: include_str!("../data/abee.json"),
    },
    EmbeddedEntry {
        id: "abfe",
        game_code: "ABFE",
        json: include_str!("../data/abfe.json"),
    },
    EmbeddedEntry {
        id: "abgj",
        game_code: "ABGJ",
        json: include_str!("../data/abgj.json"),
    },
    EmbeddedEntry {
        id: "abij",
        game_code: "ABIJ",
        json: include_str!("../data/abij.json"),
    },
    EmbeddedEntry {
        id: "abje",
        game_code: "ABJE",
        json: include_str!("../data/abje.json"),
    },
    EmbeddedEntry {
        id: "abke",
        game_code: "ABKE",
        json: include_str!("../data/abke.json"),
    },
    EmbeddedEntry {
        id: "abpe",
        game_code: "ABPE",
        json: include_str!("../data/abpe.json"),
    },
    EmbeddedEntry {
        id: "abqe",
        game_code: "ABQE",
        json: include_str!("../data/abqe.json"),
    },
    EmbeddedEntry {
        id: "abre",
        game_code: "ABRE",
        json: include_str!("../data/abre.json"),
    },
    EmbeddedEntry {
        id: "abse",
        game_code: "ABSE",
        json: include_str!("../data/abse.json"),
    },
    EmbeddedEntry {
        id: "abue",
        game_code: "ABUE",
        json: include_str!("../data/abue.json"),
    },
    EmbeddedEntry {
        id: "ac2j",
        game_code: "AC2J",
        json: include_str!("../data/ac2j.json"),
    },
    EmbeddedEntry {
        id: "ac4j",
        game_code: "AC4J",
        json: include_str!("../data/ac4j.json"),
    },
    EmbeddedEntry {
        id: "ac5e",
        game_code: "AC5E",
        json: include_str!("../data/ac5e.json"),
    },
    EmbeddedEntry {
        id: "ac8e",
        game_code: "AC8E",
        json: include_str!("../data/ac8e.json"),
    },
    EmbeddedEntry {
        id: "acbe",
        game_code: "ACBE",
        json: include_str!("../data/acbe.json"),
    },
    EmbeddedEntry {
        id: "acce",
        game_code: "ACCE",
        json: include_str!("../data/acce.json"),
    },
    EmbeddedEntry {
        id: "acge",
        game_code: "ACGE",
        json: include_str!("../data/acge.json"),
    },
    EmbeddedEntry {
        id: "ache",
        game_code: "ACHE",
        json: include_str!("../data/ache.json"),
    },
    EmbeddedEntry {
        id: "achj",
        game_code: "ACHJ",
        json: include_str!("../data/achj.json"),
    },
    EmbeddedEntry {
        id: "acij",
        game_code: "ACIJ",
        json: include_str!("../data/acij.json"),
    },
    EmbeddedEntry {
        id: "acjj",
        game_code: "ACJJ",
        json: include_str!("../data/acjj.json"),
    },
    EmbeddedEntry {
        id: "acke",
        game_code: "ACKE",
        json: include_str!("../data/acke.json"),
    },
    EmbeddedEntry {
        id: "aclj",
        game_code: "ACLJ",
        json: include_str!("../data/aclj.json"),
    },
    EmbeddedEntry {
        id: "acme",
        game_code: "ACME",
        json: include_str!("../data/acme.json"),
    },
    EmbeddedEntry {
        id: "acoj",
        game_code: "ACOJ",
        json: include_str!("../data/acoj.json"),
    },
    EmbeddedEntry {
        id: "acqe",
        game_code: "ACQE",
        json: include_str!("../data/acqe.json"),
    },
    EmbeddedEntry {
        id: "acre",
        game_code: "ACRE",
        json: include_str!("../data/acre.json"),
    },
    EmbeddedEntry {
        id: "actx",
        game_code: "ACTX",
        json: include_str!("../data/actx.json"),
    },
    EmbeddedEntry {
        id: "acuj",
        game_code: "ACUJ",
        json: include_str!("../data/acuj.json"),
    },
    EmbeddedEntry {
        id: "acve",
        game_code: "ACVE",
        json: include_str!("../data/acve.json"),
    },
    EmbeddedEntry {
        id: "acxe",
        game_code: "ACXE",
        json: include_str!("../data/acxe.json"),
    },
    EmbeddedEntry {
        id: "acye",
        game_code: "ACYE",
        json: include_str!("../data/acye.json"),
    },
    EmbeddedEntry {
        id: "aczp",
        game_code: "ACZP",
        json: include_str!("../data/aczp.json"),
    },
    EmbeddedEntry {
        id: "ad2p",
        game_code: "AD2P",
        json: include_str!("../data/ad2p.json"),
    },
    EmbeddedEntry {
        id: "ad3e",
        game_code: "AD3E",
        json: include_str!("../data/ad3e.json"),
    },
    EmbeddedEntry {
        id: "ad4e",
        game_code: "AD4E",
        json: include_str!("../data/ad4e.json"),
    },
    EmbeddedEntry {
        id: "ad5j",
        game_code: "AD5J",
        json: include_str!("../data/ad5j.json"),
    },
    EmbeddedEntry {
        id: "ad6e",
        game_code: "AD6E",
        json: include_str!("../data/ad6e.json"),
    },
    EmbeddedEntry {
        id: "ad9e",
        game_code: "AD9E",
        json: include_str!("../data/ad9e.json"),
    },
    EmbeddedEntry {
        id: "adbe",
        game_code: "ADBE",
        json: include_str!("../data/adbe.json"),
    },
    EmbeddedEntry {
        id: "addj",
        game_code: "ADDJ",
        json: include_str!("../data/addj.json"),
    },
    EmbeddedEntry {
        id: "adej",
        game_code: "ADEJ",
        json: include_str!("../data/adej.json"),
    },
    EmbeddedEntry {
        id: "adfe",
        game_code: "ADFE",
        json: include_str!("../data/adfe.json"),
    },
    EmbeddedEntry {
        id: "adhe",
        game_code: "ADHE",
        json: include_str!("../data/adhe.json"),
    },
    EmbeddedEntry {
        id: "adle",
        game_code: "ADLE",
        json: include_str!("../data/adle.json"),
    },
    EmbeddedEntry {
        id: "adme",
        game_code: "ADME",
        json: include_str!("../data/adme.json"),
    },
    EmbeddedEntry {
        id: "adne",
        game_code: "ADNE",
        json: include_str!("../data/adne.json"),
    },
    EmbeddedEntry {
        id: "adoj",
        game_code: "ADOJ",
        json: include_str!("../data/adoj.json"),
    },
    EmbeddedEntry {
        id: "adpj",
        game_code: "ADPJ",
        json: include_str!("../data/adpj.json"),
    },
    EmbeddedEntry {
        id: "adqe",
        game_code: "ADQE",
        json: include_str!("../data/adqe.json"),
    },
    EmbeddedEntry {
        id: "adrj",
        game_code: "ADRJ",
        json: include_str!("../data/adrj.json"),
    },
    EmbeddedEntry {
        id: "adsj",
        game_code: "ADSJ",
        json: include_str!("../data/adsj.json"),
    },
    EmbeddedEntry {
        id: "adue",
        game_code: "ADUE",
        json: include_str!("../data/adue.json"),
    },
    EmbeddedEntry {
        id: "adve",
        game_code: "ADVE",
        json: include_str!("../data/adve.json"),
    },
    EmbeddedEntry {
        id: "adyj",
        game_code: "ADYJ",
        json: include_str!("../data/adyj.json"),
    },
    EmbeddedEntry {
        id: "adze",
        game_code: "ADZE",
        json: include_str!("../data/adze.json"),
    },
    EmbeddedEntry {
        id: "ae2e",
        game_code: "AE2E",
        json: include_str!("../data/ae2e.json"),
    },
    EmbeddedEntry {
        id: "ae3e",
        game_code: "AE3E",
        json: include_str!("../data/ae3e.json"),
    },
    EmbeddedEntry {
        id: "ae7e",
        game_code: "AE7E",
        json: include_str!("../data/ae7e.json"),
    },
    EmbeddedEntry {
        id: "aeaj",
        game_code: "AEAJ",
        json: include_str!("../data/aeaj.json"),
    },
    EmbeddedEntry {
        id: "aecj",
        game_code: "AECJ",
        json: include_str!("../data/aecj.json"),
    },
    EmbeddedEntry {
        id: "aedp",
        game_code: "AEDP",
        json: include_str!("../data/aedp.json"),
    },
    EmbeddedEntry {
        id: "aehj",
        game_code: "AEHJ",
        json: include_str!("../data/aehj.json"),
    },
    EmbeddedEntry {
        id: "aekj",
        game_code: "AEKJ",
        json: include_str!("../data/aekj.json"),
    },
    EmbeddedEntry {
        id: "aepp",
        game_code: "AEPP",
        json: include_str!("../data/aepp.json"),
    },
    EmbeddedEntry {
        id: "aewj",
        game_code: "AEWJ",
        json: include_str!("../data/aewj.json"),
    },
    EmbeddedEntry {
        id: "aexe",
        game_code: "AEXE",
        json: include_str!("../data/aexe.json"),
    },
    EmbeddedEntry {
        id: "af3j",
        game_code: "AF3J",
        json: include_str!("../data/af3j.json"),
    },
    EmbeddedEntry {
        id: "af4j",
        game_code: "AF4J",
        json: include_str!("../data/af4j.json"),
    },
    EmbeddedEntry {
        id: "af5e",
        game_code: "AF5E",
        json: include_str!("../data/af5e.json"),
    },
    EmbeddedEntry {
        id: "af7j",
        game_code: "AF7J",
        json: include_str!("../data/af7j.json"),
    },
    EmbeddedEntry {
        id: "af8e",
        game_code: "AF8E",
        json: include_str!("../data/af8e.json"),
    },
    EmbeddedEntry {
        id: "af9j",
        game_code: "AF9J",
        json: include_str!("../data/af9j.json"),
    },
    EmbeddedEntry {
        id: "afaj",
        game_code: "AFAJ",
        json: include_str!("../data/afaj.json"),
    },
    EmbeddedEntry {
        id: "afbe",
        game_code: "AFBE",
        json: include_str!("../data/afbe.json"),
    },
    EmbeddedEntry {
        id: "afbj",
        game_code: "AFBJ",
        json: include_str!("../data/afbj.json"),
    },
    EmbeddedEntry {
        id: "afcj",
        game_code: "AFCJ",
        json: include_str!("../data/afcj.json"),
    },
    EmbeddedEntry {
        id: "afej",
        game_code: "AFEJ",
        json: include_str!("../data/afej.json"),
    },
    EmbeddedEntry {
        id: "affe",
        game_code: "AFFE",
        json: include_str!("../data/affe.json"),
    },
    EmbeddedEntry {
        id: "afje",
        game_code: "AFJE",
        json: include_str!("../data/afje.json"),
    },
    EmbeddedEntry {
        id: "aflp",
        game_code: "AFLP",
        json: include_str!("../data/aflp.json"),
    },
    EmbeddedEntry {
        id: "afmj",
        game_code: "AFMJ",
        json: include_str!("../data/afmj.json"),
    },
    EmbeddedEntry {
        id: "afnj",
        game_code: "AFNJ",
        json: include_str!("../data/afnj.json"),
    },
    EmbeddedEntry {
        id: "afpe",
        game_code: "AFPE",
        json: include_str!("../data/afpe.json"),
    },
    EmbeddedEntry {
        id: "afre",
        game_code: "AFRE",
        json: include_str!("../data/afre.json"),
    },
    EmbeddedEntry {
        id: "afuj",
        game_code: "AFUJ",
        json: include_str!("../data/afuj.json"),
    },
    EmbeddedEntry {
        id: "afwj",
        game_code: "AFWJ",
        json: include_str!("../data/afwj.json"),
    },
    EmbeddedEntry {
        id: "afxe",
        game_code: "AFXE",
        json: include_str!("../data/afxe.json"),
    },
    EmbeddedEntry {
        id: "afye",
        game_code: "AFYE",
        json: include_str!("../data/afye.json"),
    },
    EmbeddedEntry {
        id: "afze",
        game_code: "AFZE",
        json: include_str!("../data/afze.json"),
    },
    EmbeddedEntry {
        id: "ag2j",
        game_code: "AG2J",
        json: include_str!("../data/ag2j.json"),
    },
    EmbeddedEntry {
        id: "ag5e",
        game_code: "AG5E",
        json: include_str!("../data/ag5e.json"),
    },
    EmbeddedEntry {
        id: "ag6j",
        game_code: "AG6J",
        json: include_str!("../data/ag6j.json"),
    },
    EmbeddedEntry {
        id: "ag7j",
        game_code: "AG7J",
        json: include_str!("../data/ag7j.json"),
    },
    EmbeddedEntry {
        id: "ag8e",
        game_code: "AG8E",
        json: include_str!("../data/ag8e.json"),
    },
    EmbeddedEntry {
        id: "ag9j",
        game_code: "AG9J",
        json: include_str!("../data/ag9j.json"),
    },
    EmbeddedEntry {
        id: "agae",
        game_code: "AGAE",
        json: include_str!("../data/agae.json"),
    },
    EmbeddedEntry {
        id: "agbj",
        game_code: "AGBJ",
        json: include_str!("../data/agbj.json"),
    },
    EmbeddedEntry {
        id: "agce",
        game_code: "AGCE",
        json: include_str!("../data/agce.json"),
    },
    EmbeddedEntry {
        id: "agcj",
        game_code: "AGCJ",
        json: include_str!("../data/agcj.json"),
    },
    EmbeddedEntry {
        id: "agde",
        game_code: "AGDE",
        json: include_str!("../data/agde.json"),
    },
    EmbeddedEntry {
        id: "agfe",
        game_code: "AGFE",
        json: include_str!("../data/agfe.json"),
    },
    EmbeddedEntry {
        id: "aghj",
        game_code: "AGHJ",
        json: include_str!("../data/aghj.json"),
    },
    EmbeddedEntry {
        id: "agij",
        game_code: "AGIJ",
        json: include_str!("../data/agij.json"),
    },
    EmbeddedEntry {
        id: "agke",
        game_code: "AGKE",
        json: include_str!("../data/agke.json"),
    },
    EmbeddedEntry {
        id: "aglc",
        game_code: "AGLC",
        json: include_str!("../data/aglc.json"),
    },
    EmbeddedEntry {
        id: "aglj",
        game_code: "AGLJ",
        json: include_str!("../data/aglj.json"),
    },
    EmbeddedEntry {
        id: "agmj",
        game_code: "AGMJ",
        json: include_str!("../data/agmj.json"),
    },
    EmbeddedEntry {
        id: "agnj",
        game_code: "AGNJ",
        json: include_str!("../data/agnj.json"),
    },
    EmbeddedEntry {
        id: "agoj",
        game_code: "AGOJ",
        json: include_str!("../data/agoj.json"),
    },
    EmbeddedEntry {
        id: "agqp",
        game_code: "AGQP",
        json: include_str!("../data/agqp.json"),
    },
    EmbeddedEntry {
        id: "agre",
        game_code: "AGRE",
        json: include_str!("../data/agre.json"),
    },
    EmbeddedEntry {
        id: "agse",
        game_code: "AGSE",
        json: include_str!("../data/agse.json"),
    },
    EmbeddedEntry {
        id: "agtj",
        game_code: "AGTJ",
        json: include_str!("../data/agtj.json"),
    },
    EmbeddedEntry {
        id: "agvj",
        game_code: "AGVJ",
        json: include_str!("../data/agvj.json"),
    },
    EmbeddedEntry {
        id: "agwe",
        game_code: "AGWE",
        json: include_str!("../data/agwe.json"),
    },
    EmbeddedEntry {
        id: "agxe",
        game_code: "AGXE",
        json: include_str!("../data/agxe.json"),
    },
    EmbeddedEntry {
        id: "agzj",
        game_code: "AGZJ",
        json: include_str!("../data/agzj.json"),
    },
    EmbeddedEntry {
        id: "ah2e",
        game_code: "AH2E",
        json: include_str!("../data/ah2e.json"),
    },
    EmbeddedEntry {
        id: "ah3e",
        game_code: "AH3E",
        json: include_str!("../data/ah3e.json"),
    },
    EmbeddedEntry {
        id: "ah3p",
        game_code: "AH3P",
        json: include_str!("../data/ah3p.json"),
    },
    EmbeddedEntry {
        id: "ah4e",
        game_code: "AH4E",
        json: include_str!("../data/ah4e.json"),
    },
    EmbeddedEntry {
        id: "ah4p",
        game_code: "AH4P",
        json: include_str!("../data/ah4p.json"),
    },
    EmbeddedEntry {
        id: "ah5j",
        game_code: "AH5J",
        json: include_str!("../data/ah5j.json"),
    },
    EmbeddedEntry {
        id: "ah6e",
        game_code: "AH6E",
        json: include_str!("../data/ah6e.json"),
    },
    EmbeddedEntry {
        id: "ah7j",
        game_code: "AH7J",
        json: include_str!("../data/ah7j.json"),
    },
    EmbeddedEntry {
        id: "ah9e",
        game_code: "AH9E",
        json: include_str!("../data/ah9e.json"),
    },
    EmbeddedEntry {
        id: "ahaj",
        game_code: "AHAJ",
        json: include_str!("../data/ahaj.json"),
    },
    EmbeddedEntry {
        id: "ahbj",
        game_code: "AHBJ",
        json: include_str!("../data/ahbj.json"),
    },
    EmbeddedEntry {
        id: "ahcj",
        game_code: "AHCJ",
        json: include_str!("../data/ahcj.json"),
    },
    EmbeddedEntry {
        id: "ahej",
        game_code: "AHEJ",
        json: include_str!("../data/ahej.json"),
    },
    EmbeddedEntry {
        id: "ahhe",
        game_code: "AHHE",
        json: include_str!("../data/ahhe.json"),
    },
    EmbeddedEntry {
        id: "ahij",
        game_code: "AHIJ",
        json: include_str!("../data/ahij.json"),
    },
    EmbeddedEntry {
        id: "ahje",
        game_code: "AHJE",
        json: include_str!("../data/ahje.json"),
    },
    EmbeddedEntry {
        id: "ahkj",
        game_code: "AHKJ",
        json: include_str!("../data/ahkj.json"),
    },
    EmbeddedEntry {
        id: "ahle",
        game_code: "AHLE",
        json: include_str!("../data/ahle.json"),
    },
    EmbeddedEntry {
        id: "ahmj",
        game_code: "AHMJ",
        json: include_str!("../data/ahmj.json"),
    },
    EmbeddedEntry {
        id: "ahne",
        game_code: "AHNE",
        json: include_str!("../data/ahne.json"),
    },
    EmbeddedEntry {
        id: "ahoe",
        game_code: "AHOE",
        json: include_str!("../data/ahoe.json"),
    },
    EmbeddedEntry {
        id: "ahpe",
        game_code: "AHPE",
        json: include_str!("../data/ahpe.json"),
    },
    EmbeddedEntry {
        id: "ahqj",
        game_code: "AHQJ",
        json: include_str!("../data/ahqj.json"),
    },
    EmbeddedEntry {
        id: "ahre",
        game_code: "AHRE",
        json: include_str!("../data/ahre.json"),
    },
    EmbeddedEntry {
        id: "ahsj",
        game_code: "AHSJ",
        json: include_str!("../data/ahsj.json"),
    },
    EmbeddedEntry {
        id: "ahue",
        game_code: "AHUE",
        json: include_str!("../data/ahue.json"),
    },
    EmbeddedEntry {
        id: "ahvj",
        game_code: "AHVJ",
        json: include_str!("../data/ahvj.json"),
    },
    EmbeddedEntry {
        id: "ahwe",
        game_code: "AHWE",
        json: include_str!("../data/ahwe.json"),
    },
    EmbeddedEntry {
        id: "ahxj",
        game_code: "AHXJ",
        json: include_str!("../data/ahxj.json"),
    },
    EmbeddedEntry {
        id: "ahzj",
        game_code: "AHZJ",
        json: include_str!("../data/ahzj.json"),
    },
    EmbeddedEntry {
        id: "ai7j",
        game_code: "AI7J",
        json: include_str!("../data/ai7j.json"),
    },
    EmbeddedEntry {
        id: "ai9j",
        game_code: "AI9J",
        json: include_str!("../data/ai9j.json"),
    },
    EmbeddedEntry {
        id: "aibj",
        game_code: "AIBJ",
        json: include_str!("../data/aibj.json"),
    },
    EmbeddedEntry {
        id: "aicj",
        game_code: "AICJ",
        json: include_str!("../data/aicj.json"),
    },
    EmbeddedEntry {
        id: "aide",
        game_code: "AIDE",
        json: include_str!("../data/aide.json"),
    },
    EmbeddedEntry {
        id: "aiej",
        game_code: "AIEJ",
        json: include_str!("../data/aiej.json"),
    },
    EmbeddedEntry {
        id: "aihe",
        game_code: "AIHE",
        json: include_str!("../data/aihe.json"),
    },
    EmbeddedEntry {
        id: "ainj",
        game_code: "AINJ",
        json: include_str!("../data/ainj.json"),
    },
    EmbeddedEntry {
        id: "aioe",
        game_code: "AIOE",
        json: include_str!("../data/aioe.json"),
    },
    EmbeddedEntry {
        id: "aipe",
        game_code: "AIPE",
        json: include_str!("../data/aipe.json"),
    },
    EmbeddedEntry {
        id: "aisp",
        game_code: "AISP",
        json: include_str!("../data/aisp.json"),
    },
    EmbeddedEntry {
        id: "aiyj",
        game_code: "AIYJ",
        json: include_str!("../data/aiyj.json"),
    },
    EmbeddedEntry {
        id: "aj2j",
        game_code: "AJ2J",
        json: include_str!("../data/aj2j.json"),
    },
    EmbeddedEntry {
        id: "aj3e",
        game_code: "AJ3E",
        json: include_str!("../data/aj3e.json"),
    },
    EmbeddedEntry {
        id: "aj6j",
        game_code: "AJ6J",
        json: include_str!("../data/aj6j.json"),
    },
    EmbeddedEntry {
        id: "aj8j",
        game_code: "AJ8J",
        json: include_str!("../data/aj8j.json"),
    },
    EmbeddedEntry {
        id: "aj9j",
        game_code: "AJ9J",
        json: include_str!("../data/aj9j.json"),
    },
    EmbeddedEntry {
        id: "ajae",
        game_code: "AJAE",
        json: include_str!("../data/ajae.json"),
    },
    EmbeddedEntry {
        id: "ajce",
        game_code: "AJCE",
        json: include_str!("../data/ajce.json"),
    },
    EmbeddedEntry {
        id: "ajej",
        game_code: "AJEJ",
        json: include_str!("../data/ajej.json"),
    },
    EmbeddedEntry {
        id: "ajge",
        game_code: "AJGE",
        json: include_str!("../data/ajge.json"),
    },
    EmbeddedEntry {
        id: "ajhe",
        game_code: "AJHE",
        json: include_str!("../data/ajhe.json"),
    },
    EmbeddedEntry {
        id: "ajhj",
        game_code: "AJHJ",
        json: include_str!("../data/ajhj.json"),
    },
    EmbeddedEntry {
        id: "ajje",
        game_code: "AJJE",
        json: include_str!("../data/ajje.json"),
    },
    EmbeddedEntry {
        id: "ajkj",
        game_code: "AJKJ",
        json: include_str!("../data/ajkj.json"),
    },
    EmbeddedEntry {
        id: "ajle",
        game_code: "AJLE",
        json: include_str!("../data/ajle.json"),
    },
    EmbeddedEntry {
        id: "ajme",
        game_code: "AJME",
        json: include_str!("../data/ajme.json"),
    },
    EmbeddedEntry {
        id: "ajoj",
        game_code: "AJOJ",
        json: include_str!("../data/ajoj.json"),
    },
    EmbeddedEntry {
        id: "ajpj",
        game_code: "AJPJ",
        json: include_str!("../data/ajpj.json"),
    },
    EmbeddedEntry {
        id: "ajqe",
        game_code: "AJQE",
        json: include_str!("../data/ajqe.json"),
    },
    EmbeddedEntry {
        id: "ajqp",
        game_code: "AJQP",
        json: include_str!("../data/ajqp.json"),
    },
    EmbeddedEntry {
        id: "ajre",
        game_code: "AJRE",
        json: include_str!("../data/ajre.json"),
    },
    EmbeddedEntry {
        id: "ajsj",
        game_code: "AJSJ",
        json: include_str!("../data/ajsj.json"),
    },
    EmbeddedEntry {
        id: "ajte",
        game_code: "AJTE",
        json: include_str!("../data/ajte.json"),
    },
    EmbeddedEntry {
        id: "ajuj",
        game_code: "AJUJ",
        json: include_str!("../data/ajuj.json"),
    },
    EmbeddedEntry {
        id: "ajwj",
        game_code: "AJWJ",
        json: include_str!("../data/ajwj.json"),
    },
    EmbeddedEntry {
        id: "ajzj",
        game_code: "AJZJ",
        json: include_str!("../data/ajzj.json"),
    },
    EmbeddedEntry {
        id: "ak2e",
        game_code: "AK2E",
        json: include_str!("../data/ak2e.json"),
    },
    EmbeddedEntry {
        id: "ak3e",
        game_code: "AK3E",
        json: include_str!("../data/ak3e.json"),
    },
    EmbeddedEntry {
        id: "ak4j",
        game_code: "AK4J",
        json: include_str!("../data/ak4j.json"),
    },
    EmbeddedEntry {
        id: "ak5j",
        game_code: "AK5J",
        json: include_str!("../data/ak5j.json"),
    },
    EmbeddedEntry {
        id: "ak7j",
        game_code: "AK7J",
        json: include_str!("../data/ak7j.json"),
    },
    EmbeddedEntry {
        id: "ak8e",
        game_code: "AK8E",
        json: include_str!("../data/ak8e.json"),
    },
    EmbeddedEntry {
        id: "ak9e",
        game_code: "AK9E",
        json: include_str!("../data/ak9e.json"),
    },
    EmbeddedEntry {
        id: "akaj",
        game_code: "AKAJ",
        json: include_str!("../data/akaj.json"),
    },
    EmbeddedEntry {
        id: "akbe",
        game_code: "AKBE",
        json: include_str!("../data/akbe.json"),
    },
    EmbeddedEntry {
        id: "akdj",
        game_code: "AKDJ",
        json: include_str!("../data/akdj.json"),
    },
    EmbeddedEntry {
        id: "akej",
        game_code: "AKEJ",
        json: include_str!("../data/akej.json"),
    },
    EmbeddedEntry {
        id: "akfe",
        game_code: "AKFE",
        json: include_str!("../data/akfe.json"),
    },
    EmbeddedEntry {
        id: "akge",
        game_code: "AKGE",
        json: include_str!("../data/akge.json"),
    },
    EmbeddedEntry {
        id: "akle",
        game_code: "AKLE",
        json: include_str!("../data/akle.json"),
    },
    EmbeddedEntry {
        id: "akmj",
        game_code: "AKMJ",
        json: include_str!("../data/akmj.json"),
    },
    EmbeddedEntry {
        id: "akoe",
        game_code: "AKOE",
        json: include_str!("../data/akoe.json"),
    },
    EmbeddedEntry {
        id: "akpj",
        game_code: "AKPJ",
        json: include_str!("../data/akpj.json"),
    },
    EmbeddedEntry {
        id: "akrp",
        game_code: "AKRP",
        json: include_str!("../data/akrp.json"),
    },
    EmbeddedEntry {
        id: "akse",
        game_code: "AKSE",
        json: include_str!("../data/akse.json"),
    },
    EmbeddedEntry {
        id: "aktj",
        game_code: "AKTJ",
        json: include_str!("../data/aktj.json"),
    },
    EmbeddedEntry {
        id: "akuj",
        game_code: "AKUJ",
        json: include_str!("../data/akuj.json"),
    },
    EmbeddedEntry {
        id: "akvj",
        game_code: "AKVJ",
        json: include_str!("../data/akvj.json"),
    },
    EmbeddedEntry {
        id: "akwe",
        game_code: "AKWE",
        json: include_str!("../data/akwe.json"),
    },
    EmbeddedEntry {
        id: "akxe",
        game_code: "AKXE",
        json: include_str!("../data/akxe.json"),
    },
    EmbeddedEntry {
        id: "akyj",
        game_code: "AKYJ",
        json: include_str!("../data/akyj.json"),
    },
    EmbeddedEntry {
        id: "akzj",
        game_code: "AKZJ",
        json: include_str!("../data/akzj.json"),
    },
    EmbeddedEntry {
        id: "al2e",
        game_code: "AL2E",
        json: include_str!("../data/al2e.json"),
    },
    EmbeddedEntry {
        id: "al2p",
        game_code: "AL2P",
        json: include_str!("../data/al2p.json"),
    },
    EmbeddedEntry {
        id: "al3j",
        game_code: "AL3J",
        json: include_str!("../data/al3j.json"),
    },
    EmbeddedEntry {
        id: "al4e",
        game_code: "AL4E",
        json: include_str!("../data/al4e.json"),
    },
    EmbeddedEntry {
        id: "albe",
        game_code: "ALBE",
        json: include_str!("../data/albe.json"),
    },
    EmbeddedEntry {
        id: "alde",
        game_code: "ALDE",
        json: include_str!("../data/alde.json"),
    },
    EmbeddedEntry {
        id: "alee",
        game_code: "ALEE",
        json: include_str!("../data/alee.json"),
    },
    EmbeddedEntry {
        id: "alep",
        game_code: "ALEP",
        json: include_str!("../data/alep.json"),
    },
    EmbeddedEntry {
        id: "alfe",
        game_code: "ALFE",
        json: include_str!("../data/alfe.json"),
    },
    EmbeddedEntry {
        id: "alfp",
        game_code: "ALFP",
        json: include_str!("../data/alfp.json"),
    },
    EmbeddedEntry {
        id: "alge",
        game_code: "ALGE",
        json: include_str!("../data/alge.json"),
    },
    EmbeddedEntry {
        id: "alhj",
        game_code: "ALHJ",
        json: include_str!("../data/alhj.json"),
    },
    EmbeddedEntry {
        id: "alje",
        game_code: "ALJE",
        json: include_str!("../data/alje.json"),
    },
    EmbeddedEntry {
        id: "almj",
        game_code: "ALMJ",
        json: include_str!("../data/almj.json"),
    },
    EmbeddedEntry {
        id: "alne",
        game_code: "ALNE",
        json: include_str!("../data/alne.json"),
    },
    EmbeddedEntry {
        id: "aloe",
        game_code: "ALOE",
        json: include_str!("../data/aloe.json"),
    },
    EmbeddedEntry {
        id: "alpe",
        game_code: "ALPE",
        json: include_str!("../data/alpe.json"),
    },
    EmbeddedEntry {
        id: "alqj",
        game_code: "ALQJ",
        json: include_str!("../data/alqj.json"),
    },
    EmbeddedEntry {
        id: "alre",
        game_code: "ALRE",
        json: include_str!("../data/alre.json"),
    },
    EmbeddedEntry {
        id: "alse",
        game_code: "ALSE",
        json: include_str!("../data/alse.json"),
    },
    EmbeddedEntry {
        id: "alue",
        game_code: "ALUE",
        json: include_str!("../data/alue.json"),
    },
    EmbeddedEntry {
        id: "alup",
        game_code: "ALUP",
        json: include_str!("../data/alup.json"),
    },
    EmbeddedEntry {
        id: "alve",
        game_code: "ALVE",
        json: include_str!("../data/alve.json"),
    },
    EmbeddedEntry {
        id: "alxp",
        game_code: "ALXP",
        json: include_str!("../data/alxp.json"),
    },
    EmbeddedEntry {
        id: "am2p",
        game_code: "AM2P",
        json: include_str!("../data/am2p.json"),
    },
    EmbeddedEntry {
        id: "am4j",
        game_code: "AM4J",
        json: include_str!("../data/am4j.json"),
    },
    EmbeddedEntry {
        id: "am6e",
        game_code: "AM6E",
        json: include_str!("../data/am6e.json"),
    },
    EmbeddedEntry {
        id: "am7j",
        game_code: "AM7J",
        json: include_str!("../data/am7j.json"),
    },
    EmbeddedEntry {
        id: "am8e",
        game_code: "AM8E",
        json: include_str!("../data/am8e.json"),
    },
    EmbeddedEntry {
        id: "am8p",
        game_code: "AM8P",
        json: include_str!("../data/am8p.json"),
    },
    EmbeddedEntry {
        id: "am9p",
        game_code: "AM9P",
        json: include_str!("../data/am9p.json"),
    },
    EmbeddedEntry {
        id: "amae",
        game_code: "AMAE",
        json: include_str!("../data/amae.json"),
    },
    EmbeddedEntry {
        id: "ambj",
        game_code: "AMBJ",
        json: include_str!("../data/ambj.json"),
    },
    EmbeddedEntry {
        id: "amcj",
        game_code: "AMCJ",
        json: include_str!("../data/amcj.json"),
    },
    EmbeddedEntry {
        id: "amfe",
        game_code: "AMFE",
        json: include_str!("../data/amfe.json"),
    },
    EmbeddedEntry {
        id: "amge",
        game_code: "AMGE",
        json: include_str!("../data/amge.json"),
    },
    EmbeddedEntry {
        id: "amhe",
        game_code: "AMHE",
        json: include_str!("../data/amhe.json"),
    },
    EmbeddedEntry {
        id: "amhp",
        game_code: "AMHP",
        json: include_str!("../data/amhp.json"),
    },
    EmbeddedEntry {
        id: "amjj",
        game_code: "AMJJ",
        json: include_str!("../data/amjj.json"),
    },
    EmbeddedEntry {
        id: "amke",
        game_code: "AMKE",
        json: include_str!("../data/amke.json"),
    },
    EmbeddedEntry {
        id: "amle",
        game_code: "AMLE",
        json: include_str!("../data/amle.json"),
    },
    EmbeddedEntry {
        id: "ammj",
        game_code: "AMMJ",
        json: include_str!("../data/ammj.json"),
    },
    EmbeddedEntry {
        id: "amnj",
        game_code: "AMNJ",
        json: include_str!("../data/amnj.json"),
    },
    EmbeddedEntry {
        id: "amoj",
        game_code: "AMOJ",
        json: include_str!("../data/amoj.json"),
    },
    EmbeddedEntry {
        id: "ampj",
        game_code: "AMPJ",
        json: include_str!("../data/ampj.json"),
    },
    EmbeddedEntry {
        id: "amre",
        game_code: "AMRE",
        json: include_str!("../data/amre.json"),
    },
    EmbeddedEntry {
        id: "amsj",
        game_code: "AMSJ",
        json: include_str!("../data/amsj.json"),
    },
    EmbeddedEntry {
        id: "amte",
        game_code: "AMTE",
        json: include_str!("../data/amte.json"),
    },
    EmbeddedEntry {
        id: "amtp",
        game_code: "AMTP",
        json: include_str!("../data/amtp.json"),
    },
    EmbeddedEntry {
        id: "amuj",
        game_code: "AMUJ",
        json: include_str!("../data/amuj.json"),
    },
    EmbeddedEntry {
        id: "amvj",
        game_code: "AMVJ",
        json: include_str!("../data/amvj.json"),
    },
    EmbeddedEntry {
        id: "amwe",
        game_code: "AMWE",
        json: include_str!("../data/amwe.json"),
    },
    EmbeddedEntry {
        id: "amye",
        game_code: "AMYE",
        json: include_str!("../data/amye.json"),
    },
    EmbeddedEntry {
        id: "amyp",
        game_code: "AMYP",
        json: include_str!("../data/amyp.json"),
    },
    EmbeddedEntry {
        id: "amze",
        game_code: "AMZE",
        json: include_str!("../data/amze.json"),
    },
    EmbeddedEntry {
        id: "an2j",
        game_code: "AN2J",
        json: include_str!("../data/an2j.json"),
    },
    EmbeddedEntry {
        id: "an3e",
        game_code: "AN3E",
        json: include_str!("../data/an3e.json"),
    },
    EmbeddedEntry {
        id: "an4e",
        game_code: "AN4E",
        json: include_str!("../data/an4e.json"),
    },
    EmbeddedEntry {
        id: "an5j",
        game_code: "AN5J",
        json: include_str!("../data/an5j.json"),
    },
    EmbeddedEntry {
        id: "an6e",
        game_code: "AN6E",
        json: include_str!("../data/an6e.json"),
    },
    EmbeddedEntry {
        id: "an7j",
        game_code: "AN7J",
        json: include_str!("../data/an7j.json"),
    },
    EmbeddedEntry {
        id: "an8e",
        game_code: "AN8E",
        json: include_str!("../data/an8e.json"),
    },
    EmbeddedEntry {
        id: "an8p",
        game_code: "AN8P",
        json: include_str!("../data/an8p.json"),
    },
    EmbeddedEntry {
        id: "an9j",
        game_code: "AN9J",
        json: include_str!("../data/an9j.json"),
    },
    EmbeddedEntry {
        id: "anaj",
        game_code: "ANAJ",
        json: include_str!("../data/anaj.json"),
    },
    EmbeddedEntry {
        id: "anbj",
        game_code: "ANBJ",
        json: include_str!("../data/anbj.json"),
    },
    EmbeddedEntry {
        id: "ance",
        game_code: "ANCE",
        json: include_str!("../data/ance.json"),
    },
    EmbeddedEntry {
        id: "anfj",
        game_code: "ANFJ",
        json: include_str!("../data/anfj.json"),
    },
    EmbeddedEntry {
        id: "anhe",
        game_code: "ANHE",
        json: include_str!("../data/anhe.json"),
    },
    EmbeddedEntry {
        id: "anje",
        game_code: "ANJE",
        json: include_str!("../data/anje.json"),
    },
    EmbeddedEntry {
        id: "anle",
        game_code: "ANLE",
        json: include_str!("../data/anle.json"),
    },
    EmbeddedEntry {
        id: "annj",
        game_code: "ANNJ",
        json: include_str!("../data/annj.json"),
    },
    EmbeddedEntry {
        id: "anoj",
        game_code: "ANOJ",
        json: include_str!("../data/anoj.json"),
    },
    EmbeddedEntry {
        id: "anpj",
        game_code: "ANPJ",
        json: include_str!("../data/anpj.json"),
    },
    EmbeddedEntry {
        id: "anqe",
        game_code: "ANQE",
        json: include_str!("../data/anqe.json"),
    },
    EmbeddedEntry {
        id: "ansj",
        game_code: "ANSJ",
        json: include_str!("../data/ansj.json"),
    },
    EmbeddedEntry {
        id: "antj",
        game_code: "ANTJ",
        json: include_str!("../data/antj.json"),
    },
    EmbeddedEntry {
        id: "anvj",
        game_code: "ANVJ",
        json: include_str!("../data/anvj.json"),
    },
    EmbeddedEntry {
        id: "anwj",
        game_code: "ANWJ",
        json: include_str!("../data/anwj.json"),
    },
    EmbeddedEntry {
        id: "anxe",
        game_code: "ANXE",
        json: include_str!("../data/anxe.json"),
    },
    EmbeddedEntry {
        id: "anxp",
        game_code: "ANXP",
        json: include_str!("../data/anxp.json"),
    },
    EmbeddedEntry {
        id: "anyj",
        game_code: "ANYJ",
        json: include_str!("../data/anyj.json"),
    },
    EmbeddedEntry {
        id: "ao2j",
        game_code: "AO2J",
        json: include_str!("../data/ao2j.json"),
    },
    EmbeddedEntry {
        id: "ao4e",
        game_code: "AO4E",
        json: include_str!("../data/ao4e.json"),
    },
    EmbeddedEntry {
        id: "ao7j",
        game_code: "AO7J",
        json: include_str!("../data/ao7j.json"),
    },
    EmbeddedEntry {
        id: "aocj",
        game_code: "AOCJ",
        json: include_str!("../data/aocj.json"),
    },
    EmbeddedEntry {
        id: "aodj",
        game_code: "AODJ",
        json: include_str!("../data/aodj.json"),
    },
    EmbeddedEntry {
        id: "aoee",
        game_code: "AOEE",
        json: include_str!("../data/aoee.json"),
    },
    EmbeddedEntry {
        id: "aoex",
        game_code: "AOEX",
        json: include_str!("../data/aoex.json"),
    },
    EmbeddedEntry {
        id: "aoge",
        game_code: "AOGE",
        json: include_str!("../data/aoge.json"),
    },
    EmbeddedEntry {
        id: "aohj",
        game_code: "AOHJ",
        json: include_str!("../data/aohj.json"),
    },
    EmbeddedEntry {
        id: "aoie",
        game_code: "AOIE",
        json: include_str!("../data/aoie.json"),
    },
    EmbeddedEntry {
        id: "aokj",
        game_code: "AOKJ",
        json: include_str!("../data/aokj.json"),
    },
    EmbeddedEntry {
        id: "aome",
        game_code: "AOME",
        json: include_str!("../data/aome.json"),
    },
    EmbeddedEntry {
        id: "aone",
        game_code: "AONE",
        json: include_str!("../data/aone.json"),
    },
    EmbeddedEntry {
        id: "aopj",
        game_code: "AOPJ",
        json: include_str!("../data/aopj.json"),
    },
    EmbeddedEntry {
        id: "aorj",
        game_code: "AORJ",
        json: include_str!("../data/aorj.json"),
    },
    EmbeddedEntry {
        id: "aose",
        game_code: "AOSE",
        json: include_str!("../data/aose.json"),
    },
    EmbeddedEntry {
        id: "aosj",
        game_code: "AOSJ",
        json: include_str!("../data/aosj.json"),
    },
    EmbeddedEntry {
        id: "aowe",
        game_code: "AOWE",
        json: include_str!("../data/aowe.json"),
    },
    EmbeddedEntry {
        id: "ap3j",
        game_code: "AP3J",
        json: include_str!("../data/ap3j.json"),
    },
    EmbeddedEntry {
        id: "ap4j",
        game_code: "AP4J",
        json: include_str!("../data/ap4j.json"),
    },
    EmbeddedEntry {
        id: "ap5e",
        game_code: "AP5E",
        json: include_str!("../data/ap5e.json"),
    },
    EmbeddedEntry {
        id: "ap5p",
        game_code: "AP5P",
        json: include_str!("../data/ap5p.json"),
    },
    EmbeddedEntry {
        id: "ap6j",
        game_code: "AP6J",
        json: include_str!("../data/ap6j.json"),
    },
    EmbeddedEntry {
        id: "ap8e",
        game_code: "AP8E",
        json: include_str!("../data/ap8e.json"),
    },
    EmbeddedEntry {
        id: "ap8p",
        game_code: "AP8P",
        json: include_str!("../data/ap8p.json"),
    },
    EmbeddedEntry {
        id: "ap9p",
        game_code: "AP9P",
        json: include_str!("../data/ap9p.json"),
    },
    EmbeddedEntry {
        id: "apbe",
        game_code: "APBE",
        json: include_str!("../data/apbe.json"),
    },
    EmbeddedEntry {
        id: "apbj",
        game_code: "APBJ",
        json: include_str!("../data/apbj.json"),
    },
    EmbeddedEntry {
        id: "apde",
        game_code: "APDE",
        json: include_str!("../data/apde.json"),
    },
    EmbeddedEntry {
        id: "apdp",
        game_code: "APDP",
        json: include_str!("../data/apdp.json"),
    },
    EmbeddedEntry {
        id: "apjj",
        game_code: "APJJ",
        json: include_str!("../data/apjj.json"),
    },
    EmbeddedEntry {
        id: "aplp",
        game_code: "APLP",
        json: include_str!("../data/aplp.json"),
    },
    EmbeddedEntry {
        id: "apnj",
        game_code: "APNJ",
        json: include_str!("../data/apnj.json"),
    },
    EmbeddedEntry {
        id: "apte",
        game_code: "APTE",
        json: include_str!("../data/apte.json"),
    },
    EmbeddedEntry {
        id: "aptp",
        game_code: "APTP",
        json: include_str!("../data/aptp.json"),
    },
    EmbeddedEntry {
        id: "apuj",
        game_code: "APUJ",
        json: include_str!("../data/apuj.json"),
    },
    EmbeddedEntry {
        id: "apxe",
        game_code: "APXE",
        json: include_str!("../data/apxe.json"),
    },
    EmbeddedEntry {
        id: "apxp",
        game_code: "APXP",
        json: include_str!("../data/apxp.json"),
    },
    EmbeddedEntry {
        id: "apye",
        game_code: "APYE",
        json: include_str!("../data/apye.json"),
    },
    EmbeddedEntry {
        id: "apyj",
        game_code: "APYJ",
        json: include_str!("../data/apyj.json"),
    },
    EmbeddedEntry {
        id: "apzp",
        game_code: "APZP",
        json: include_str!("../data/apzp.json"),
    },
    EmbeddedEntry {
        id: "aq2j",
        game_code: "AQ2J",
        json: include_str!("../data/aq2j.json"),
    },
    EmbeddedEntry {
        id: "aq2p",
        game_code: "AQ2P",
        json: include_str!("../data/aq2p.json"),
    },
    EmbeddedEntry {
        id: "aqae",
        game_code: "AQAE",
        json: include_str!("../data/aqae.json"),
    },
    EmbeddedEntry {
        id: "aqap",
        game_code: "AQAP",
        json: include_str!("../data/aqap.json"),
    },
    EmbeddedEntry {
        id: "aqbp",
        game_code: "AQBP",
        json: include_str!("../data/aqbp.json"),
    },
    EmbeddedEntry {
        id: "aqcj",
        game_code: "AQCJ",
        json: include_str!("../data/aqcj.json"),
    },
    EmbeddedEntry {
        id: "aqme",
        game_code: "AQME",
        json: include_str!("../data/aqme.json"),
    },
    EmbeddedEntry {
        id: "aqmp",
        game_code: "AQMP",
        json: include_str!("../data/aqmp.json"),
    },
    EmbeddedEntry {
        id: "aqte",
        game_code: "AQTE",
        json: include_str!("../data/aqte.json"),
    },
    EmbeddedEntry {
        id: "aqwe",
        game_code: "AQWE",
        json: include_str!("../data/aqwe.json"),
    },
    EmbeddedEntry {
        id: "aqxe",
        game_code: "AQXE",
        json: include_str!("../data/aqxe.json"),
    },
    EmbeddedEntry {
        id: "ar3e",
        game_code: "AR3E",
        json: include_str!("../data/ar3e.json"),
    },
    EmbeddedEntry {
        id: "ar6e",
        game_code: "AR6E",
        json: include_str!("../data/ar6e.json"),
    },
    EmbeddedEntry {
        id: "ar7j",
        game_code: "AR7J",
        json: include_str!("../data/ar7j.json"),
    },
    EmbeddedEntry {
        id: "ar8e",
        game_code: "AR8E",
        json: include_str!("../data/ar8e.json"),
    },
    EmbeddedEntry {
        id: "araj",
        game_code: "ARAJ",
        json: include_str!("../data/araj.json"),
    },
    EmbeddedEntry {
        id: "arbe",
        game_code: "ARBE",
        json: include_str!("../data/arbe.json"),
    },
    EmbeddedEntry {
        id: "aree",
        game_code: "AREE",
        json: include_str!("../data/aree.json"),
    },
    EmbeddedEntry {
        id: "arhj",
        game_code: "ARHJ",
        json: include_str!("../data/arhj.json"),
    },
    EmbeddedEntry {
        id: "arij",
        game_code: "ARIJ",
        json: include_str!("../data/arij.json"),
    },
    EmbeddedEntry {
        id: "arjj",
        game_code: "ARJJ",
        json: include_str!("../data/arjj.json"),
    },
    EmbeddedEntry {
        id: "arme",
        game_code: "ARME",
        json: include_str!("../data/arme.json"),
    },
    EmbeddedEntry {
        id: "arnj",
        game_code: "ARNJ",
        json: include_str!("../data/arnj.json"),
    },
    EmbeddedEntry {
        id: "arop",
        game_code: "AROP",
        json: include_str!("../data/arop.json"),
    },
    EmbeddedEntry {
        id: "arpe",
        game_code: "ARPE",
        json: include_str!("../data/arpe.json"),
    },
    EmbeddedEntry {
        id: "arsp",
        game_code: "ARSP",
        json: include_str!("../data/arsp.json"),
    },
    EmbeddedEntry {
        id: "arue",
        game_code: "ARUE",
        json: include_str!("../data/arue.json"),
    },
    EmbeddedEntry {
        id: "arvj",
        game_code: "ARVJ",
        json: include_str!("../data/arvj.json"),
    },
    EmbeddedEntry {
        id: "arwp",
        game_code: "ARWP",
        json: include_str!("../data/arwp.json"),
    },
    EmbeddedEntry {
        id: "arye",
        game_code: "ARYE",
        json: include_str!("../data/arye.json"),
    },
    EmbeddedEntry {
        id: "arzj",
        game_code: "ARZJ",
        json: include_str!("../data/arzj.json"),
    },
    EmbeddedEntry {
        id: "as2e",
        game_code: "AS2E",
        json: include_str!("../data/as2e.json"),
    },
    EmbeddedEntry {
        id: "as3e",
        game_code: "AS3E",
        json: include_str!("../data/as3e.json"),
    },
    EmbeddedEntry {
        id: "as4e",
        game_code: "AS4E",
        json: include_str!("../data/as4e.json"),
    },
    EmbeddedEntry {
        id: "as5e",
        game_code: "AS5E",
        json: include_str!("../data/as5e.json"),
    },
    EmbeddedEntry {
        id: "as6p",
        game_code: "AS6P",
        json: include_str!("../data/as6p.json"),
    },
    EmbeddedEntry {
        id: "asbj",
        game_code: "ASBJ",
        json: include_str!("../data/asbj.json"),
    },
    EmbeddedEntry {
        id: "asfj",
        game_code: "ASFJ",
        json: include_str!("../data/asfj.json"),
    },
    EmbeddedEntry {
        id: "ashj",
        game_code: "ASHJ",
        json: include_str!("../data/ashj.json"),
    },
    EmbeddedEntry {
        id: "asie",
        game_code: "ASIE",
        json: include_str!("../data/asie.json"),
    },
    EmbeddedEntry {
        id: "askj",
        game_code: "ASKJ",
        json: include_str!("../data/askj.json"),
    },
    EmbeddedEntry {
        id: "asmj",
        game_code: "ASMJ",
        json: include_str!("../data/asmj.json"),
    },
    EmbeddedEntry {
        id: "asnb",
        game_code: "ASNB",
        json: include_str!("../data/asnb.json"),
    },
    EmbeddedEntry {
        id: "asoe",
        game_code: "ASOE",
        json: include_str!("../data/asoe.json"),
    },
    EmbeddedEntry {
        id: "asoj",
        game_code: "ASOJ",
        json: include_str!("../data/asoj.json"),
    },
    EmbeddedEntry {
        id: "asop",
        game_code: "ASOP",
        json: include_str!("../data/asop.json"),
    },
    EmbeddedEntry {
        id: "asrj",
        game_code: "ASRJ",
        json: include_str!("../data/asrj.json"),
    },
    EmbeddedEntry {
        id: "asse",
        game_code: "ASSE",
        json: include_str!("../data/asse.json"),
    },
    EmbeddedEntry {
        id: "astc",
        game_code: "ASTC",
        json: include_str!("../data/astc.json"),
    },
    EmbeddedEntry {
        id: "astj",
        game_code: "ASTJ",
        json: include_str!("../data/astj.json"),
    },
    EmbeddedEntry {
        id: "asvj",
        game_code: "ASVJ",
        json: include_str!("../data/asvj.json"),
    },
    EmbeddedEntry {
        id: "asxj",
        game_code: "ASXJ",
        json: include_str!("../data/asxj.json"),
    },
    EmbeddedEntry {
        id: "asye",
        game_code: "ASYE",
        json: include_str!("../data/asye.json"),
    },
    EmbeddedEntry {
        id: "at2j",
        game_code: "AT2J",
        json: include_str!("../data/at2j.json"),
    },
    EmbeddedEntry {
        id: "at3e",
        game_code: "AT3E",
        json: include_str!("../data/at3e.json"),
    },
    EmbeddedEntry {
        id: "at3f",
        game_code: "AT3F",
        json: include_str!("../data/at3f.json"),
    },
    EmbeddedEntry {
        id: "at5e",
        game_code: "AT5E",
        json: include_str!("../data/at5e.json"),
    },
    EmbeddedEntry {
        id: "at6e",
        game_code: "AT6E",
        json: include_str!("../data/at6e.json"),
    },
    EmbeddedEntry {
        id: "at8p",
        game_code: "AT8P",
        json: include_str!("../data/at8p.json"),
    },
    EmbeddedEntry {
        id: "at9e",
        game_code: "AT9E",
        json: include_str!("../data/at9e.json"),
    },
    EmbeddedEntry {
        id: "atae",
        game_code: "ATAE",
        json: include_str!("../data/atae.json"),
    },
    EmbeddedEntry {
        id: "atbj",
        game_code: "ATBJ",
        json: include_str!("../data/atbj.json"),
    },
    EmbeddedEntry {
        id: "atce",
        game_code: "ATCE",
        json: include_str!("../data/atce.json"),
    },
    EmbeddedEntry {
        id: "atdj",
        game_code: "ATDJ",
        json: include_str!("../data/atdj.json"),
    },
    EmbeddedEntry {
        id: "atee",
        game_code: "ATEE",
        json: include_str!("../data/atee.json"),
    },
    EmbeddedEntry {
        id: "atfp",
        game_code: "ATFP",
        json: include_str!("../data/atfp.json"),
    },
    EmbeddedEntry {
        id: "athe",
        game_code: "ATHE",
        json: include_str!("../data/athe.json"),
    },
    EmbeddedEntry {
        id: "atij",
        game_code: "ATIJ",
        json: include_str!("../data/atij.json"),
    },
    EmbeddedEntry {
        id: "atke",
        game_code: "ATKE",
        json: include_str!("../data/atke.json"),
    },
    EmbeddedEntry {
        id: "atme",
        game_code: "ATME",
        json: include_str!("../data/atme.json"),
    },
    EmbeddedEntry {
        id: "atoe",
        game_code: "ATOE",
        json: include_str!("../data/atoe.json"),
    },
    EmbeddedEntry {
        id: "atpj",
        game_code: "ATPJ",
        json: include_str!("../data/atpj.json"),
    },
    EmbeddedEntry {
        id: "atqp",
        game_code: "ATQP",
        json: include_str!("../data/atqp.json"),
    },
    EmbeddedEntry {
        id: "atrj",
        game_code: "ATRJ",
        json: include_str!("../data/atrj.json"),
    },
    EmbeddedEntry {
        id: "atsj",
        game_code: "ATSJ",
        json: include_str!("../data/atsj.json"),
    },
    EmbeddedEntry {
        id: "atup",
        game_code: "ATUP",
        json: include_str!("../data/atup.json"),
    },
    EmbeddedEntry {
        id: "atxp",
        game_code: "ATXP",
        json: include_str!("../data/atxp.json"),
    },
    EmbeddedEntry {
        id: "atyj",
        game_code: "ATYJ",
        json: include_str!("../data/atyj.json"),
    },
    EmbeddedEntry {
        id: "atzj",
        game_code: "ATZJ",
        json: include_str!("../data/atzj.json"),
    },
    EmbeddedEntry {
        id: "au2e",
        game_code: "AU2E",
        json: include_str!("../data/au2e.json"),
    },
    EmbeddedEntry {
        id: "au3p",
        game_code: "AU3P",
        json: include_str!("../data/au3p.json"),
    },
    EmbeddedEntry {
        id: "aucj",
        game_code: "AUCJ",
        json: include_str!("../data/aucj.json"),
    },
    EmbeddedEntry {
        id: "auej",
        game_code: "AUEJ",
        json: include_str!("../data/auej.json"),
    },
    EmbeddedEntry {
        id: "ausj",
        game_code: "AUSJ",
        json: include_str!("../data/ausj.json"),
    },
    EmbeddedEntry {
        id: "auxe",
        game_code: "AUXE",
        json: include_str!("../data/auxe.json"),
    },
    EmbeddedEntry {
        id: "auyj",
        game_code: "AUYJ",
        json: include_str!("../data/auyj.json"),
    },
    EmbeddedEntry {
        id: "av3e",
        game_code: "AV3E",
        json: include_str!("../data/av3e.json"),
    },
    EmbeddedEntry {
        id: "avaj",
        game_code: "AVAJ",
        json: include_str!("../data/avaj.json"),
    },
    EmbeddedEntry {
        id: "avce",
        game_code: "AVCE",
        json: include_str!("../data/avce.json"),
    },
    EmbeddedEntry {
        id: "avdj",
        game_code: "AVDJ",
        json: include_str!("../data/avdj.json"),
    },
    EmbeddedEntry {
        id: "avee",
        game_code: "AVEE",
        json: include_str!("../data/avee.json"),
    },
    EmbeddedEntry {
        id: "avfj",
        game_code: "AVFJ",
        json: include_str!("../data/avfj.json"),
    },
    EmbeddedEntry {
        id: "avij",
        game_code: "AVIJ",
        json: include_str!("../data/avij.json"),
    },
    EmbeddedEntry {
        id: "avke",
        game_code: "AVKE",
        json: include_str!("../data/avke.json"),
    },
    EmbeddedEntry {
        id: "avkp",
        game_code: "AVKP",
        json: include_str!("../data/avkp.json"),
    },
    EmbeddedEntry {
        id: "avmj",
        game_code: "AVMJ",
        json: include_str!("../data/avmj.json"),
    },
    EmbeddedEntry {
        id: "avre",
        game_code: "AVRE",
        json: include_str!("../data/avre.json"),
    },
    EmbeddedEntry {
        id: "avse",
        game_code: "AVSE",
        json: include_str!("../data/avse.json"),
    },
    EmbeddedEntry {
        id: "avte",
        game_code: "AVTE",
        json: include_str!("../data/avte.json"),
    },
    EmbeddedEntry {
        id: "avtp",
        game_code: "AVTP",
        json: include_str!("../data/avtp.json"),
    },
    EmbeddedEntry {
        id: "avyd",
        game_code: "AVYD",
        json: include_str!("../data/avyd.json"),
    },
    EmbeddedEntry {
        id: "avye",
        game_code: "AVYE",
        json: include_str!("../data/avye.json"),
    },
    EmbeddedEntry {
        id: "avze",
        game_code: "AVZE",
        json: include_str!("../data/avze.json"),
    },
    EmbeddedEntry {
        id: "avzp",
        game_code: "AVZP",
        json: include_str!("../data/avzp.json"),
    },
    EmbeddedEntry {
        id: "aw2e",
        game_code: "AW2E",
        json: include_str!("../data/aw2e.json"),
    },
    EmbeddedEntry {
        id: "aw3j",
        game_code: "AW3J",
        json: include_str!("../data/aw3j.json"),
    },
    EmbeddedEntry {
        id: "aw4e",
        game_code: "AW4E",
        json: include_str!("../data/aw4e.json"),
    },
    EmbeddedEntry {
        id: "aw7j",
        game_code: "AW7J",
        json: include_str!("../data/aw7j.json"),
    },
    EmbeddedEntry {
        id: "aw8e",
        game_code: "AW8E",
        json: include_str!("../data/aw8e.json"),
    },
    EmbeddedEntry {
        id: "aw9e",
        game_code: "AW9E",
        json: include_str!("../data/aw9e.json"),
    },
    EmbeddedEntry {
        id: "awae",
        game_code: "AWAE",
        json: include_str!("../data/awae.json"),
    },
    EmbeddedEntry {
        id: "awde",
        game_code: "AWDE",
        json: include_str!("../data/awde.json"),
    },
    EmbeddedEntry {
        id: "awej",
        game_code: "AWEJ",
        json: include_str!("../data/awej.json"),
    },
    EmbeddedEntry {
        id: "awgp",
        game_code: "AWGP",
        json: include_str!("../data/awgp.json"),
    },
    EmbeddedEntry {
        id: "awie",
        game_code: "AWIE",
        json: include_str!("../data/awie.json"),
    },
    EmbeddedEntry {
        id: "awkj",
        game_code: "AWKJ",
        json: include_str!("../data/awkj.json"),
    },
    EmbeddedEntry {
        id: "awoe",
        game_code: "AWOE",
        json: include_str!("../data/awoe.json"),
    },
    EmbeddedEntry {
        id: "awpj",
        game_code: "AWPJ",
        json: include_str!("../data/awpj.json"),
    },
    EmbeddedEntry {
        id: "awqe",
        game_code: "AWQE",
        json: include_str!("../data/awqe.json"),
    },
    EmbeddedEntry {
        id: "awre",
        game_code: "AWRE",
        json: include_str!("../data/awre.json"),
    },
    EmbeddedEntry {
        id: "awrp",
        game_code: "AWRP",
        json: include_str!("../data/awrp.json"),
    },
    EmbeddedEntry {
        id: "awue",
        game_code: "AWUE",
        json: include_str!("../data/awue.json"),
    },
    EmbeddedEntry {
        id: "awup",
        game_code: "AWUP",
        json: include_str!("../data/awup.json"),
    },
    EmbeddedEntry {
        id: "awve",
        game_code: "AWVE",
        json: include_str!("../data/awve.json"),
    },
    EmbeddedEntry {
        id: "awwe",
        game_code: "AWWE",
        json: include_str!("../data/awwe.json"),
    },
    EmbeddedEntry {
        id: "awxe",
        game_code: "AWXE",
        json: include_str!("../data/awxe.json"),
    },
    EmbeddedEntry {
        id: "awzj",
        game_code: "AWZJ",
        json: include_str!("../data/awzj.json"),
    },
    EmbeddedEntry {
        id: "ax2e",
        game_code: "AX2E",
        json: include_str!("../data/ax2e.json"),
    },
    EmbeddedEntry {
        id: "ax3e",
        game_code: "AX3E",
        json: include_str!("../data/ax3e.json"),
    },
    EmbeddedEntry {
        id: "ax4e",
        game_code: "AX4E",
        json: include_str!("../data/ax4e.json"),
    },
    EmbeddedEntry {
        id: "ax4p",
        game_code: "AX4P",
        json: include_str!("../data/ax4p.json"),
    },
    EmbeddedEntry {
        id: "axbj",
        game_code: "AXBJ",
        json: include_str!("../data/axbj.json"),
    },
    EmbeddedEntry {
        id: "axde",
        game_code: "AXDE",
        json: include_str!("../data/axde.json"),
    },
    EmbeddedEntry {
        id: "axdp",
        game_code: "AXDP",
        json: include_str!("../data/axdp.json"),
    },
    EmbeddedEntry {
        id: "axhj",
        game_code: "AXHJ",
        json: include_str!("../data/axhj.json"),
    },
    EmbeddedEntry {
        id: "axme",
        game_code: "AXME",
        json: include_str!("../data/axme.json"),
    },
    EmbeddedEntry {
        id: "axpe",
        game_code: "AXPE",
        json: include_str!("../data/axpe.json"),
    },
    EmbeddedEntry {
        id: "axre",
        game_code: "AXRE",
        json: include_str!("../data/axre.json"),
    },
    EmbeddedEntry {
        id: "axse",
        game_code: "AXSE",
        json: include_str!("../data/axse.json"),
    },
    EmbeddedEntry {
        id: "axsp",
        game_code: "AXSP",
        json: include_str!("../data/axsp.json"),
    },
    EmbeddedEntry {
        id: "axte",
        game_code: "AXTE",
        json: include_str!("../data/axte.json"),
    },
    EmbeddedEntry {
        id: "axve",
        game_code: "AXVE",
        json: include_str!("../data/axve.json"),
    },
    EmbeddedEntry {
        id: "axxp",
        game_code: "AXXP",
        json: include_str!("../data/axxp.json"),
    },
    EmbeddedEntry {
        id: "axye",
        game_code: "AXYE",
        json: include_str!("../data/axye.json"),
    },
    EmbeddedEntry {
        id: "ay2p",
        game_code: "AY2P",
        json: include_str!("../data/ay2p.json"),
    },
    EmbeddedEntry {
        id: "ay3e",
        game_code: "AY3E",
        json: include_str!("../data/ay3e.json"),
    },
    EmbeddedEntry {
        id: "ay5e",
        game_code: "AY5E",
        json: include_str!("../data/ay5e.json"),
    },
    EmbeddedEntry {
        id: "ay6j",
        game_code: "AY6J",
        json: include_str!("../data/ay6j.json"),
    },
    EmbeddedEntry {
        id: "ay7e",
        game_code: "AY7E",
        json: include_str!("../data/ay7e.json"),
    },
    EmbeddedEntry {
        id: "ay7j",
        game_code: "AY7J",
        json: include_str!("../data/ay7j.json"),
    },
    EmbeddedEntry {
        id: "ay8e",
        game_code: "AY8E",
        json: include_str!("../data/ay8e.json"),
    },
    EmbeddedEntry {
        id: "ayaj",
        game_code: "AYAJ",
        json: include_str!("../data/ayaj.json"),
    },
    EmbeddedEntry {
        id: "aybe",
        game_code: "AYBE",
        json: include_str!("../data/aybe.json"),
    },
    EmbeddedEntry {
        id: "ayce",
        game_code: "AYCE",
        json: include_str!("../data/ayce.json"),
    },
    EmbeddedEntry {
        id: "ayde",
        game_code: "AYDE",
        json: include_str!("../data/ayde.json"),
    },
    EmbeddedEntry {
        id: "ayej",
        game_code: "AYEJ",
        json: include_str!("../data/ayej.json"),
    },
    EmbeddedEntry {
        id: "ayfe",
        game_code: "AYFE",
        json: include_str!("../data/ayfe.json"),
    },
    EmbeddedEntry {
        id: "ayge",
        game_code: "AYGE",
        json: include_str!("../data/ayge.json"),
    },
    EmbeddedEntry {
        id: "ayhe",
        game_code: "AYHE",
        json: include_str!("../data/ayhe.json"),
    },
    EmbeddedEntry {
        id: "ayke",
        game_code: "AYKE",
        json: include_str!("../data/ayke.json"),
    },
    EmbeddedEntry {
        id: "ayle",
        game_code: "AYLE",
        json: include_str!("../data/ayle.json"),
    },
    EmbeddedEntry {
        id: "aymj",
        game_code: "AYMJ",
        json: include_str!("../data/aymj.json"),
    },
    EmbeddedEntry {
        id: "aynp",
        game_code: "AYNP",
        json: include_str!("../data/aynp.json"),
    },
    EmbeddedEntry {
        id: "ayrj",
        game_code: "AYRJ",
        json: include_str!("../data/ayrj.json"),
    },
    EmbeddedEntry {
        id: "aysj",
        game_code: "AYSJ",
        json: include_str!("../data/aysj.json"),
    },
    EmbeddedEntry {
        id: "aywe",
        game_code: "AYWE",
        json: include_str!("../data/aywe.json"),
    },
    EmbeddedEntry {
        id: "aywp",
        game_code: "AYWP",
        json: include_str!("../data/aywp.json"),
    },
    EmbeddedEntry {
        id: "ayze",
        game_code: "AYZE",
        json: include_str!("../data/ayze.json"),
    },
    EmbeddedEntry {
        id: "az2e",
        game_code: "AZ2E",
        json: include_str!("../data/az2e.json"),
    },
    EmbeddedEntry {
        id: "az3j",
        game_code: "AZ3J",
        json: include_str!("../data/az3j.json"),
    },
    EmbeddedEntry {
        id: "az8e",
        game_code: "AZ8E",
        json: include_str!("../data/az8e.json"),
    },
    EmbeddedEntry {
        id: "az9j",
        game_code: "AZ9J",
        json: include_str!("../data/az9j.json"),
    },
    EmbeddedEntry {
        id: "azbj",
        game_code: "AZBJ",
        json: include_str!("../data/azbj.json"),
    },
    EmbeddedEntry {
        id: "azce",
        game_code: "AZCE",
        json: include_str!("../data/azce.json"),
    },
    EmbeddedEntry {
        id: "azee",
        game_code: "AZEE",
        json: include_str!("../data/azee.json"),
    },
    EmbeddedEntry {
        id: "azfe",
        game_code: "AZFE",
        json: include_str!("../data/azfe.json"),
    },
    EmbeddedEntry {
        id: "azfp",
        game_code: "AZFP",
        json: include_str!("../data/azfp.json"),
    },
    EmbeddedEntry {
        id: "azgj",
        game_code: "AZGJ",
        json: include_str!("../data/azgj.json"),
    },
    EmbeddedEntry {
        id: "azje",
        game_code: "AZJE",
        json: include_str!("../data/azje.json"),
    },
    EmbeddedEntry {
        id: "azjj",
        game_code: "AZJJ",
        json: include_str!("../data/azjj.json"),
    },
    EmbeddedEntry {
        id: "azkj",
        game_code: "AZKJ",
        json: include_str!("../data/azkj.json"),
    },
    EmbeddedEntry {
        id: "azle",
        game_code: "AZLE",
        json: include_str!("../data/azle.json"),
    },
    EmbeddedEntry {
        id: "azlp",
        game_code: "AZLP",
        json: include_str!("../data/azlp.json"),
    },
    EmbeddedEntry {
        id: "azoj",
        game_code: "AZOJ",
        json: include_str!("../data/azoj.json"),
    },
    EmbeddedEntry {
        id: "azpe",
        game_code: "AZPE",
        json: include_str!("../data/azpe.json"),
    },
    EmbeddedEntry {
        id: "azse",
        game_code: "AZSE",
        json: include_str!("../data/azse.json"),
    },
    EmbeddedEntry {
        id: "aztj",
        game_code: "AZTJ",
        json: include_str!("../data/aztj.json"),
    },
    EmbeddedEntry {
        id: "azue",
        game_code: "AZUE",
        json: include_str!("../data/azue.json"),
    },
    EmbeddedEntry {
        id: "azup",
        game_code: "AZUP",
        json: include_str!("../data/azup.json"),
    },
    EmbeddedEntry {
        id: "azwe",
        game_code: "AZWE",
        json: include_str!("../data/azwe.json"),
    },
    EmbeddedEntry {
        id: "azwp",
        game_code: "AZWP",
        json: include_str!("../data/azwp.json"),
    },
    EmbeddedEntry {
        id: "b08j",
        game_code: "B08J",
        json: include_str!("../data/b08j.json"),
    },
    EmbeddedEntry {
        id: "b23e",
        game_code: "B23E",
        json: include_str!("../data/b23e.json"),
    },
    EmbeddedEntry {
        id: "b24e",
        game_code: "B24E",
        json: include_str!("../data/b24e.json"),
    },
    EmbeddedEntry {
        id: "b26e",
        game_code: "B26E",
        json: include_str!("../data/b26e.json"),
    },
    EmbeddedEntry {
        id: "b27e",
        game_code: "B27E",
        json: include_str!("../data/b27e.json"),
    },
    EmbeddedEntry {
        id: "b27p",
        game_code: "B27P",
        json: include_str!("../data/b27p.json"),
    },
    EmbeddedEntry {
        id: "b2ap",
        game_code: "B2AP",
        json: include_str!("../data/b2ap.json"),
    },
    EmbeddedEntry {
        id: "b2bp",
        game_code: "B2BP",
        json: include_str!("../data/b2bp.json"),
    },
    EmbeddedEntry {
        id: "b2de",
        game_code: "B2DE",
        json: include_str!("../data/b2de.json"),
    },
    EmbeddedEntry {
        id: "b2hp",
        game_code: "B2HP",
        json: include_str!("../data/b2hp.json"),
    },
    EmbeddedEntry {
        id: "b2kj",
        game_code: "B2KJ",
        json: include_str!("../data/b2kj.json"),
    },
    EmbeddedEntry {
        id: "b2le",
        game_code: "B2LE",
        json: include_str!("../data/b2le.json"),
    },
    EmbeddedEntry {
        id: "b2me",
        game_code: "B2ME",
        json: include_str!("../data/b2me.json"),
    },
    EmbeddedEntry {
        id: "b2mp",
        game_code: "B2MP",
        json: include_str!("../data/b2mp.json"),
    },
    EmbeddedEntry {
        id: "b2ne",
        game_code: "B2NE",
        json: include_str!("../data/b2ne.json"),
    },
    EmbeddedEntry {
        id: "b2oj",
        game_code: "B2OJ",
        json: include_str!("../data/b2oj.json"),
    },
    EmbeddedEntry {
        id: "b2pj",
        game_code: "B2PJ",
        json: include_str!("../data/b2pj.json"),
    },
    EmbeddedEntry {
        id: "b2qp",
        game_code: "B2QP",
        json: include_str!("../data/b2qp.json"),
    },
    EmbeddedEntry {
        id: "b2re",
        game_code: "B2RE",
        json: include_str!("../data/b2re.json"),
    },
    EmbeddedEntry {
        id: "b2rj",
        game_code: "B2RJ",
        json: include_str!("../data/b2rj.json"),
    },
    EmbeddedEntry {
        id: "b2sj",
        game_code: "B2SJ",
        json: include_str!("../data/b2sj.json"),
    },
    EmbeddedEntry {
        id: "b2te",
        game_code: "B2TE",
        json: include_str!("../data/b2te.json"),
    },
    EmbeddedEntry {
        id: "b2we",
        game_code: "B2WE",
        json: include_str!("../data/b2we.json"),
    },
    EmbeddedEntry {
        id: "b33e",
        game_code: "B33E",
        json: include_str!("../data/b33e.json"),
    },
    EmbeddedEntry {
        id: "b34e",
        game_code: "B34E",
        json: include_str!("../data/b34e.json"),
    },
    EmbeddedEntry {
        id: "b35p",
        game_code: "B35P",
        json: include_str!("../data/b35p.json"),
    },
    EmbeddedEntry {
        id: "b36e",
        game_code: "B36E",
        json: include_str!("../data/b36e.json"),
    },
    EmbeddedEntry {
        id: "b3ae",
        game_code: "B3AE",
        json: include_str!("../data/b3ae.json"),
    },
    EmbeddedEntry {
        id: "b3cj",
        game_code: "B3CJ",
        json: include_str!("../data/b3cj.json"),
    },
    EmbeddedEntry {
        id: "b3dj",
        game_code: "B3DJ",
        json: include_str!("../data/b3dj.json"),
    },
    EmbeddedEntry {
        id: "b3ej",
        game_code: "B3EJ",
        json: include_str!("../data/b3ej.json"),
    },
    EmbeddedEntry {
        id: "b3ge",
        game_code: "B3GE",
        json: include_str!("../data/b3ge.json"),
    },
    EmbeddedEntry {
        id: "b3he",
        game_code: "B3HE",
        json: include_str!("../data/b3he.json"),
    },
    EmbeddedEntry {
        id: "b3hp",
        game_code: "B3HP",
        json: include_str!("../data/b3hp.json"),
    },
    EmbeddedEntry {
        id: "b3ij",
        game_code: "B3IJ",
        json: include_str!("../data/b3ij.json"),
    },
    EmbeddedEntry {
        id: "b3kj",
        game_code: "B3KJ",
        json: include_str!("../data/b3kj.json"),
    },
    EmbeddedEntry {
        id: "b3mj",
        game_code: "B3MJ",
        json: include_str!("../data/b3mj.json"),
    },
    EmbeddedEntry {
        id: "b3pj",
        game_code: "B3PJ",
        json: include_str!("../data/b3pj.json"),
    },
    EmbeddedEntry {
        id: "b3qj",
        game_code: "B3QJ",
        json: include_str!("../data/b3qj.json"),
    },
    EmbeddedEntry {
        id: "b3re",
        game_code: "B3RE",
        json: include_str!("../data/b3re.json"),
    },
    EmbeddedEntry {
        id: "b3se",
        game_code: "B3SE",
        json: include_str!("../data/b3se.json"),
    },
    EmbeddedEntry {
        id: "b3tj",
        game_code: "B3TJ",
        json: include_str!("../data/b3tj.json"),
    },
    EmbeddedEntry {
        id: "b3xe",
        game_code: "B3XE",
        json: include_str!("../data/b3xe.json"),
    },
    EmbeddedEntry {
        id: "b3ye",
        game_code: "B3YE",
        json: include_str!("../data/b3ye.json"),
    },
    EmbeddedEntry {
        id: "b3yp",
        game_code: "B3YP",
        json: include_str!("../data/b3yp.json"),
    },
    EmbeddedEntry {
        id: "b3ze",
        game_code: "B3ZE",
        json: include_str!("../data/b3ze.json"),
    },
    EmbeddedEntry {
        id: "b42j",
        game_code: "B42J",
        json: include_str!("../data/b42j.json"),
    },
    EmbeddedEntry {
        id: "b43j",
        game_code: "B43J",
        json: include_str!("../data/b43j.json"),
    },
    EmbeddedEntry {
        id: "b44p",
        game_code: "B44P",
        json: include_str!("../data/b44p.json"),
    },
    EmbeddedEntry {
        id: "b46e",
        game_code: "B46E",
        json: include_str!("../data/b46e.json"),
    },
    EmbeddedEntry {
        id: "b4be",
        game_code: "B4BE",
        json: include_str!("../data/b4be.json"),
    },
    EmbeddedEntry {
        id: "b4gj",
        game_code: "B4GJ",
        json: include_str!("../data/b4gj.json"),
    },
    EmbeddedEntry {
        id: "b4ie",
        game_code: "B4IE",
        json: include_str!("../data/b4ie.json"),
    },
    EmbeddedEntry {
        id: "b4kj",
        game_code: "B4KJ",
        json: include_str!("../data/b4kj.json"),
    },
    EmbeddedEntry {
        id: "b4lj",
        game_code: "B4LJ",
        json: include_str!("../data/b4lj.json"),
    },
    EmbeddedEntry {
        id: "b4me",
        game_code: "B4ME",
        json: include_str!("../data/b4me.json"),
    },
    EmbeddedEntry {
        id: "b4oe",
        game_code: "B4OE",
        json: include_str!("../data/b4oe.json"),
    },
    EmbeddedEntry {
        id: "b4ox",
        game_code: "B4OX",
        json: include_str!("../data/b4ox.json"),
    },
    EmbeddedEntry {
        id: "b4pj",
        game_code: "B4PJ",
        json: include_str!("../data/b4pj.json"),
    },
    EmbeddedEntry {
        id: "b4rj",
        game_code: "B4RJ",
        json: include_str!("../data/b4rj.json"),
    },
    EmbeddedEntry {
        id: "b4sj",
        game_code: "B4SJ",
        json: include_str!("../data/b4sj.json"),
    },
    EmbeddedEntry {
        id: "b4te",
        game_code: "B4TE",
        json: include_str!("../data/b4te.json"),
    },
    EmbeddedEntry {
        id: "b4ue",
        game_code: "B4UE",
        json: include_str!("../data/b4ue.json"),
    },
    EmbeddedEntry {
        id: "b4we",
        game_code: "B4WE",
        json: include_str!("../data/b4we.json"),
    },
    EmbeddedEntry {
        id: "b4ze",
        game_code: "B4ZE",
        json: include_str!("../data/b4ze.json"),
    },
    EmbeddedEntry {
        id: "b52p",
        game_code: "B52P",
        json: include_str!("../data/b52p.json"),
    },
    EmbeddedEntry {
        id: "b53e",
        game_code: "B53E",
        json: include_str!("../data/b53e.json"),
    },
    EmbeddedEntry {
        id: "b54e",
        game_code: "B54E",
        json: include_str!("../data/b54e.json"),
    },
    EmbeddedEntry {
        id: "b5ap",
        game_code: "B5AP",
        json: include_str!("../data/b5ap.json"),
    },
    EmbeddedEntry {
        id: "b63e",
        game_code: "B63E",
        json: include_str!("../data/b63e.json"),
    },
    EmbeddedEntry {
        id: "b63p",
        game_code: "B63P",
        json: include_str!("../data/b63p.json"),
    },
    EmbeddedEntry {
        id: "b6jj",
        game_code: "B6JJ",
        json: include_str!("../data/b6jj.json"),
    },
    EmbeddedEntry {
        id: "b6me",
        game_code: "B6ME",
        json: include_str!("../data/b6me.json"),
    },
    EmbeddedEntry {
        id: "b6pe",
        game_code: "B6PE",
        json: include_str!("../data/b6pe.json"),
    },
    EmbeddedEntry {
        id: "b6we",
        game_code: "B6WE",
        json: include_str!("../data/b6we.json"),
    },
    EmbeddedEntry {
        id: "b6ze",
        game_code: "B6ZE",
        json: include_str!("../data/b6ze.json"),
    },
    EmbeddedEntry {
        id: "b7fe",
        game_code: "B7FE",
        json: include_str!("../data/b7fe.json"),
    },
    EmbeddedEntry {
        id: "b7me",
        game_code: "B7ME",
        json: include_str!("../data/b7me.json"),
    },
    EmbeddedEntry {
        id: "b82e",
        game_code: "B82E",
        json: include_str!("../data/b82e.json"),
    },
    EmbeddedEntry {
        id: "b83e",
        game_code: "B83E",
        json: include_str!("../data/b83e.json"),
    },
    EmbeddedEntry {
        id: "b85a",
        game_code: "B85A",
        json: include_str!("../data/b85a.json"),
    },
    EmbeddedEntry {
        id: "b85p",
        game_code: "B85P",
        json: include_str!("../data/b85p.json"),
    },
    EmbeddedEntry {
        id: "b88e",
        game_code: "B88E",
        json: include_str!("../data/b88e.json"),
    },
    EmbeddedEntry {
        id: "b8ae",
        game_code: "B8AE",
        json: include_str!("../data/b8ae.json"),
    },
    EmbeddedEntry {
        id: "b8ce",
        game_code: "B8CE",
        json: include_str!("../data/b8ce.json"),
    },
    EmbeddedEntry {
        id: "b8ee",
        game_code: "B8EE",
        json: include_str!("../data/b8ee.json"),
    },
    EmbeddedEntry {
        id: "b8fe",
        game_code: "B8FE",
        json: include_str!("../data/b8fe.json"),
    },
    EmbeddedEntry {
        id: "b8ke",
        game_code: "B8KE",
        json: include_str!("../data/b8ke.json"),
    },
    EmbeddedEntry {
        id: "b8me",
        game_code: "B8ME",
        json: include_str!("../data/b8me.json"),
    },
    EmbeddedEntry {
        id: "b8pj",
        game_code: "B8PJ",
        json: include_str!("../data/b8pj.json"),
    },
    EmbeddedEntry {
        id: "b8qe",
        game_code: "B8QE",
        json: include_str!("../data/b8qe.json"),
    },
    EmbeddedEntry {
        id: "b8se",
        game_code: "B8SE",
        json: include_str!("../data/b8se.json"),
    },
    EmbeddedEntry {
        id: "b94d",
        game_code: "B94D",
        json: include_str!("../data/b94d.json"),
    },
    EmbeddedEntry {
        id: "b9aj",
        game_code: "B9AJ",
        json: include_str!("../data/b9aj.json"),
    },
    EmbeddedEntry {
        id: "b9bj",
        game_code: "B9BJ",
        json: include_str!("../data/b9bj.json"),
    },
    EmbeddedEntry {
        id: "b9cj",
        game_code: "B9CJ",
        json: include_str!("../data/b9cj.json"),
    },
    EmbeddedEntry {
        id: "b9sp",
        game_code: "B9SP",
        json: include_str!("../data/b9sp.json"),
    },
    EmbeddedEntry {
        id: "b9tj",
        game_code: "B9TJ",
        json: include_str!("../data/b9tj.json"),
    },
    EmbeddedEntry {
        id: "babj",
        game_code: "BABJ",
        json: include_str!("../data/babj.json"),
    },
    EmbeddedEntry {
        id: "bade",
        game_code: "BADE",
        json: include_str!("../data/bade.json"),
    },
    EmbeddedEntry {
        id: "badp",
        game_code: "BADP",
        json: include_str!("../data/badp.json"),
    },
    EmbeddedEntry {
        id: "bagj",
        game_code: "BAGJ",
        json: include_str!("../data/bagj.json"),
    },
    EmbeddedEntry {
        id: "bahp",
        game_code: "BAHP",
        json: include_str!("../data/bahp.json"),
    },
    EmbeddedEntry {
        id: "baje",
        game_code: "BAJE",
        json: include_str!("../data/baje.json"),
    },
    EmbeddedEntry {
        id: "bale",
        game_code: "BALE",
        json: include_str!("../data/bale.json"),
    },
    EmbeddedEntry {
        id: "bamj",
        game_code: "BAMJ",
        json: include_str!("../data/bamj.json"),
    },
    EmbeddedEntry {
        id: "bape",
        game_code: "BAPE",
        json: include_str!("../data/bape.json"),
    },
    EmbeddedEntry {
        id: "baqp",
        game_code: "BAQP",
        json: include_str!("../data/baqp.json"),
    },
    EmbeddedEntry {
        id: "barp",
        game_code: "BARP",
        json: include_str!("../data/barp.json"),
    },
    EmbeddedEntry {
        id: "basj",
        game_code: "BASJ",
        json: include_str!("../data/basj.json"),
    },
    EmbeddedEntry {
        id: "bave",
        game_code: "BAVE",
        json: include_str!("../data/bave.json"),
    },
    EmbeddedEntry {
        id: "bawe",
        game_code: "BAWE",
        json: include_str!("../data/bawe.json"),
    },
    EmbeddedEntry {
        id: "baxj",
        game_code: "BAXJ",
        json: include_str!("../data/baxj.json"),
    },
    EmbeddedEntry {
        id: "bayj",
        game_code: "BAYJ",
        json: include_str!("../data/bayj.json"),
    },
    EmbeddedEntry {
        id: "bazj",
        game_code: "BAZJ",
        json: include_str!("../data/bazj.json"),
    },
    EmbeddedEntry {
        id: "bb2e",
        game_code: "BB2E",
        json: include_str!("../data/bb2e.json"),
    },
    EmbeddedEntry {
        id: "bb7e",
        game_code: "BB7E",
        json: include_str!("../data/bb7e.json"),
    },
    EmbeddedEntry {
        id: "bb8e",
        game_code: "BB8E",
        json: include_str!("../data/bb8e.json"),
    },
    EmbeddedEntry {
        id: "bb9j",
        game_code: "BB9J",
        json: include_str!("../data/bb9j.json"),
    },
    EmbeddedEntry {
        id: "bbae",
        game_code: "BBAE",
        json: include_str!("../data/bbae.json"),
    },
    EmbeddedEntry {
        id: "bbfj",
        game_code: "BBFJ",
        json: include_str!("../data/bbfj.json"),
    },
    EmbeddedEntry {
        id: "bbge",
        game_code: "BBGE",
        json: include_str!("../data/bbge.json"),
    },
    EmbeddedEntry {
        id: "bbie",
        game_code: "BBIE",
        json: include_str!("../data/bbie.json"),
    },
    EmbeddedEntry {
        id: "bbke",
        game_code: "BBKE",
        json: include_str!("../data/bbke.json"),
    },
    EmbeddedEntry {
        id: "bbkp",
        game_code: "BBKP",
        json: include_str!("../data/bbkp.json"),
    },
    EmbeddedEntry {
        id: "bble",
        game_code: "BBLE",
        json: include_str!("../data/bble.json"),
    },
    EmbeddedEntry {
        id: "bbme",
        game_code: "BBME",
        json: include_str!("../data/bbme.json"),
    },
    EmbeddedEntry {
        id: "bbmj",
        game_code: "BBMJ",
        json: include_str!("../data/bbmj.json"),
    },
    EmbeddedEntry {
        id: "bbne",
        game_code: "BBNE",
        json: include_str!("../data/bbne.json"),
    },
    EmbeddedEntry {
        id: "bbqj",
        game_code: "BBQJ",
        json: include_str!("../data/bbqj.json"),
    },
    EmbeddedEntry {
        id: "bbre",
        game_code: "BBRE",
        json: include_str!("../data/bbre.json"),
    },
    EmbeddedEntry {
        id: "bbsj",
        game_code: "BBSJ",
        json: include_str!("../data/bbsj.json"),
    },
    EmbeddedEntry {
        id: "bbve",
        game_code: "BBVE",
        json: include_str!("../data/bbve.json"),
    },
    EmbeddedEntry {
        id: "bbye",
        game_code: "BBYE",
        json: include_str!("../data/bbye.json"),
    },
    EmbeddedEntry {
        id: "bbyx",
        game_code: "BBYX",
        json: include_str!("../data/bbyx.json"),
    },
    EmbeddedEntry {
        id: "bc2j",
        game_code: "BC2J",
        json: include_str!("../data/bc2j.json"),
    },
    EmbeddedEntry {
        id: "bc7e",
        game_code: "BC7E",
        json: include_str!("../data/bc7e.json"),
    },
    EmbeddedEntry {
        id: "bc9e",
        game_code: "BC9E",
        json: include_str!("../data/bc9e.json"),
    },
    EmbeddedEntry {
        id: "bcae",
        game_code: "BCAE",
        json: include_str!("../data/bcae.json"),
    },
    EmbeddedEntry {
        id: "bcbe",
        game_code: "BCBE",
        json: include_str!("../data/bcbe.json"),
    },
    EmbeddedEntry {
        id: "bcce",
        game_code: "BCCE",
        json: include_str!("../data/bcce.json"),
    },
    EmbeddedEntry {
        id: "bcde",
        game_code: "BCDE",
        json: include_str!("../data/bcde.json"),
    },
    EmbeddedEntry {
        id: "bcdp",
        game_code: "BCDP",
        json: include_str!("../data/bcdp.json"),
    },
    EmbeddedEntry {
        id: "bcfe",
        game_code: "BCFE",
        json: include_str!("../data/bcfe.json"),
    },
    EmbeddedEntry {
        id: "bcge",
        game_code: "BCGE",
        json: include_str!("../data/bcge.json"),
    },
    EmbeddedEntry {
        id: "bcgp",
        game_code: "BCGP",
        json: include_str!("../data/bcgp.json"),
    },
    EmbeddedEntry {
        id: "bche",
        game_code: "BCHE",
        json: include_str!("../data/bche.json"),
    },
    EmbeddedEntry {
        id: "bcje",
        game_code: "BCJE",
        json: include_str!("../data/bcje.json"),
    },
    EmbeddedEntry {
        id: "bcjp",
        game_code: "BCJP",
        json: include_str!("../data/bcjp.json"),
    },
    EmbeddedEntry {
        id: "bcke",
        game_code: "BCKE",
        json: include_str!("../data/bcke.json"),
    },
    EmbeddedEntry {
        id: "bcme",
        game_code: "BCME",
        json: include_str!("../data/bcme.json"),
    },
    EmbeddedEntry {
        id: "bcne",
        game_code: "BCNE",
        json: include_str!("../data/bcne.json"),
    },
    EmbeddedEntry {
        id: "bcqe",
        game_code: "BCQE",
        json: include_str!("../data/bcqe.json"),
    },
    EmbeddedEntry {
        id: "bcrp",
        game_code: "BCRP",
        json: include_str!("../data/bcrp.json"),
    },
    EmbeddedEntry {
        id: "bcsp",
        game_code: "BCSP",
        json: include_str!("../data/bcsp.json"),
    },
    EmbeddedEntry {
        id: "bcuj",
        game_code: "BCUJ",
        json: include_str!("../data/bcuj.json"),
    },
    EmbeddedEntry {
        id: "bcve",
        game_code: "BCVE",
        json: include_str!("../data/bcve.json"),
    },
    EmbeddedEntry {
        id: "bcwe",
        game_code: "BCWE",
        json: include_str!("../data/bcwe.json"),
    },
    EmbeddedEntry {
        id: "bcye",
        game_code: "BCYE",
        json: include_str!("../data/bcye.json"),
    },
    EmbeddedEntry {
        id: "bcze",
        game_code: "BCZE",
        json: include_str!("../data/bcze.json"),
    },
    EmbeddedEntry {
        id: "bd2j",
        game_code: "BD2J",
        json: include_str!("../data/bd2j.json"),
    },
    EmbeddedEntry {
        id: "bd3j",
        game_code: "BD3J",
        json: include_str!("../data/bd3j.json"),
    },
    EmbeddedEntry {
        id: "bd4e",
        game_code: "BD4E",
        json: include_str!("../data/bd4e.json"),
    },
    EmbeddedEntry {
        id: "bd5j",
        game_code: "BD5J",
        json: include_str!("../data/bd5j.json"),
    },
    EmbeddedEntry {
        id: "bd6e",
        game_code: "BD6E",
        json: include_str!("../data/bd6e.json"),
    },
    EmbeddedEntry {
        id: "bd7e",
        game_code: "BD7E",
        json: include_str!("../data/bd7e.json"),
    },
    EmbeddedEntry {
        id: "bd8e",
        game_code: "BD8E",
        json: include_str!("../data/bd8e.json"),
    },
    EmbeddedEntry {
        id: "bdaj",
        game_code: "BDAJ",
        json: include_str!("../data/bdaj.json"),
    },
    EmbeddedEntry {
        id: "bdbe",
        game_code: "BDBE",
        json: include_str!("../data/bdbe.json"),
    },
    EmbeddedEntry {
        id: "bdcj",
        game_code: "BDCJ",
        json: include_str!("../data/bdcj.json"),
    },
    EmbeddedEntry {
        id: "bdge",
        game_code: "BDGE",
        json: include_str!("../data/bdge.json"),
    },
    EmbeddedEntry {
        id: "bdhj",
        game_code: "BDHJ",
        json: include_str!("../data/bdhj.json"),
    },
    EmbeddedEntry {
        id: "bdij",
        game_code: "BDIJ",
        json: include_str!("../data/bdij.json"),
    },
    EmbeddedEntry {
        id: "bdjj",
        game_code: "BDJJ",
        json: include_str!("../data/bdjj.json"),
    },
    EmbeddedEntry {
        id: "bdkj",
        game_code: "BDKJ",
        json: include_str!("../data/bdkj.json"),
    },
    EmbeddedEntry {
        id: "bdlj",
        game_code: "BDLJ",
        json: include_str!("../data/bdlj.json"),
    },
    EmbeddedEntry {
        id: "bdmj",
        game_code: "BDMJ",
        json: include_str!("../data/bdmj.json"),
    },
    EmbeddedEntry {
        id: "bdnj",
        game_code: "BDNJ",
        json: include_str!("../data/bdnj.json"),
    },
    EmbeddedEntry {
        id: "bdpe",
        game_code: "BDPE",
        json: include_str!("../data/bdpe.json"),
    },
    EmbeddedEntry {
        id: "bdqe",
        game_code: "BDQE",
        json: include_str!("../data/bdqe.json"),
    },
    EmbeddedEntry {
        id: "bdrj",
        game_code: "BDRJ",
        json: include_str!("../data/bdrj.json"),
    },
    EmbeddedEntry {
        id: "bdse",
        game_code: "BDSE",
        json: include_str!("../data/bdse.json"),
    },
    EmbeddedEntry {
        id: "bdsp",
        game_code: "BDSP",
        json: include_str!("../data/bdsp.json"),
    },
    EmbeddedEntry {
        id: "bdte",
        game_code: "BDTE",
        json: include_str!("../data/bdte.json"),
    },
    EmbeddedEntry {
        id: "bdue",
        game_code: "BDUE",
        json: include_str!("../data/bdue.json"),
    },
    EmbeddedEntry {
        id: "bdve",
        game_code: "BDVE",
        json: include_str!("../data/bdve.json"),
    },
    EmbeddedEntry {
        id: "bdxe",
        game_code: "BDXE",
        json: include_str!("../data/bdxe.json"),
    },
    EmbeddedEntry {
        id: "bdxj",
        game_code: "BDXJ",
        json: include_str!("../data/bdxj.json"),
    },
    EmbeddedEntry {
        id: "bdyj",
        game_code: "BDYJ",
        json: include_str!("../data/bdyj.json"),
    },
    EmbeddedEntry {
        id: "be2j",
        game_code: "BE2J",
        json: include_str!("../data/be2j.json"),
    },
    EmbeddedEntry {
        id: "be3e",
        game_code: "BE3E",
        json: include_str!("../data/be3e.json"),
    },
    EmbeddedEntry {
        id: "be4j",
        game_code: "BE4J",
        json: include_str!("../data/be4j.json"),
    },
    EmbeddedEntry {
        id: "be8e",
        game_code: "BE8E",
        json: include_str!("../data/be8e.json"),
    },
    EmbeddedEntry {
        id: "beae",
        game_code: "BEAE",
        json: include_str!("../data/beae.json"),
    },
    EmbeddedEntry {
        id: "becj",
        game_code: "BECJ",
        json: include_str!("../data/becj.json"),
    },
    EmbeddedEntry {
        id: "bede",
        game_code: "BEDE",
        json: include_str!("../data/bede.json"),
    },
    EmbeddedEntry {
        id: "bedp",
        game_code: "BEDP",
        json: include_str!("../data/bedp.json"),
    },
    EmbeddedEntry {
        id: "beep",
        game_code: "BEEP",
        json: include_str!("../data/beep.json"),
    },
    EmbeddedEntry {
        id: "befe",
        game_code: "BEFE",
        json: include_str!("../data/befe.json"),
    },
    EmbeddedEntry {
        id: "bejj",
        game_code: "BEJJ",
        json: include_str!("../data/bejj.json"),
    },
    EmbeddedEntry {
        id: "bene",
        game_code: "BENE",
        json: include_str!("../data/bene.json"),
    },
    EmbeddedEntry {
        id: "benp",
        game_code: "BENP",
        json: include_str!("../data/benp.json"),
    },
    EmbeddedEntry {
        id: "bese",
        game_code: "BESE",
        json: include_str!("../data/bese.json"),
    },
    EmbeddedEntry {
        id: "beve",
        game_code: "BEVE",
        json: include_str!("../data/beve.json"),
    },
    EmbeddedEntry {
        id: "bexe",
        game_code: "BEXE",
        json: include_str!("../data/bexe.json"),
    },
    EmbeddedEntry {
        id: "bexp",
        game_code: "BEXP",
        json: include_str!("../data/bexp.json"),
    },
    EmbeddedEntry {
        id: "beye",
        game_code: "BEYE",
        json: include_str!("../data/beye.json"),
    },
    EmbeddedEntry {
        id: "bf4e",
        game_code: "BF4E",
        json: include_str!("../data/bf4e.json"),
    },
    EmbeddedEntry {
        id: "bf4p",
        game_code: "BF4P",
        json: include_str!("../data/bf4p.json"),
    },
    EmbeddedEntry {
        id: "bf5e",
        game_code: "BF5E",
        json: include_str!("../data/bf5e.json"),
    },
    EmbeddedEntry {
        id: "bf6e",
        game_code: "BF6E",
        json: include_str!("../data/bf6e.json"),
    },
    EmbeddedEntry {
        id: "bf7e",
        game_code: "BF7E",
        json: include_str!("../data/bf7e.json"),
    },
    EmbeddedEntry {
        id: "bfbp",
        game_code: "BFBP",
        json: include_str!("../data/bfbp.json"),
    },
    EmbeddedEntry {
        id: "bfcj",
        game_code: "BFCJ",
        json: include_str!("../data/bfcj.json"),
    },
    EmbeddedEntry {
        id: "bfdj",
        game_code: "BFDJ",
        json: include_str!("../data/bfdj.json"),
    },
    EmbeddedEntry {
        id: "bfee",
        game_code: "BFEE",
        json: include_str!("../data/bfee.json"),
    },
    EmbeddedEntry {
        id: "bfep",
        game_code: "BFEP",
        json: include_str!("../data/bfep.json"),
    },
    EmbeddedEntry {
        id: "bffe",
        game_code: "BFFE",
        json: include_str!("../data/bffe.json"),
    },
    EmbeddedEntry {
        id: "bfge",
        game_code: "BFGE",
        json: include_str!("../data/bfge.json"),
    },
    EmbeddedEntry {
        id: "bfie",
        game_code: "BFIE",
        json: include_str!("../data/bfie.json"),
    },
    EmbeddedEntry {
        id: "bfje",
        game_code: "BFJE",
        json: include_str!("../data/bfje.json"),
    },
    EmbeddedEntry {
        id: "bfke",
        game_code: "BFKE",
        json: include_str!("../data/bfke.json"),
    },
    EmbeddedEntry {
        id: "bfkp",
        game_code: "BFKP",
        json: include_str!("../data/bfkp.json"),
    },
    EmbeddedEntry {
        id: "bfle",
        game_code: "BFLE",
        json: include_str!("../data/bfle.json"),
    },
    EmbeddedEntry {
        id: "bflp",
        game_code: "BFLP",
        json: include_str!("../data/bflp.json"),
    },
    EmbeddedEntry {
        id: "bfmj",
        game_code: "BFMJ",
        json: include_str!("../data/bfmj.json"),
    },
    EmbeddedEntry {
        id: "bfpj",
        game_code: "BFPJ",
        json: include_str!("../data/bfpj.json"),
    },
    EmbeddedEntry {
        id: "bfqe",
        game_code: "BFQE",
        json: include_str!("../data/bfqe.json"),
    },
    EmbeddedEntry {
        id: "bfrp",
        game_code: "BFRP",
        json: include_str!("../data/bfrp.json"),
    },
    EmbeddedEntry {
        id: "bftj",
        game_code: "BFTJ",
        json: include_str!("../data/bftj.json"),
    },
    EmbeddedEntry {
        id: "bfue",
        game_code: "BFUE",
        json: include_str!("../data/bfue.json"),
    },
    EmbeddedEntry {
        id: "bfvj",
        game_code: "BFVJ",
        json: include_str!("../data/bfvj.json"),
    },
    EmbeddedEntry {
        id: "bfxe",
        game_code: "BFXE",
        json: include_str!("../data/bfxe.json"),
    },
    EmbeddedEntry {
        id: "bfye",
        game_code: "BFYE",
        json: include_str!("../data/bfye.json"),
    },
    EmbeddedEntry {
        id: "bfyp",
        game_code: "BFYP",
        json: include_str!("../data/bfyp.json"),
    },
    EmbeddedEntry {
        id: "bfze",
        game_code: "BFZE",
        json: include_str!("../data/bfze.json"),
    },
    EmbeddedEntry {
        id: "bfzj",
        game_code: "BFZJ",
        json: include_str!("../data/bfzj.json"),
    },
    EmbeddedEntry {
        id: "bg2j",
        game_code: "BG2J",
        json: include_str!("../data/bg2j.json"),
    },
    EmbeddedEntry {
        id: "bg3e",
        game_code: "BG3E",
        json: include_str!("../data/bg3e.json"),
    },
    EmbeddedEntry {
        id: "bg4j",
        game_code: "BG4J",
        json: include_str!("../data/bg4j.json"),
    },
    EmbeddedEntry {
        id: "bg5e",
        game_code: "BG5E",
        json: include_str!("../data/bg5e.json"),
    },
    EmbeddedEntry {
        id: "bg8j",
        game_code: "BG8J",
        json: include_str!("../data/bg8j.json"),
    },
    EmbeddedEntry {
        id: "bg9e",
        game_code: "BG9E",
        json: include_str!("../data/bg9e.json"),
    },
    EmbeddedEntry {
        id: "bgaj",
        game_code: "BGAJ",
        json: include_str!("../data/bgaj.json"),
    },
    EmbeddedEntry {
        id: "bgbj",
        game_code: "BGBJ",
        json: include_str!("../data/bgbj.json"),
    },
    EmbeddedEntry {
        id: "bgce",
        game_code: "BGCE",
        json: include_str!("../data/bgce.json"),
    },
    EmbeddedEntry {
        id: "bgde",
        game_code: "BGDE",
        json: include_str!("../data/bgde.json"),
    },
    EmbeddedEntry {
        id: "bgdp",
        game_code: "BGDP",
        json: include_str!("../data/bgdp.json"),
    },
    EmbeddedEntry {
        id: "bgee",
        game_code: "BGEE",
        json: include_str!("../data/bgee.json"),
    },
    EmbeddedEntry {
        id: "bgfj",
        game_code: "BGFJ",
        json: include_str!("../data/bgfj.json"),
    },
    EmbeddedEntry {
        id: "bghj",
        game_code: "BGHJ",
        json: include_str!("../data/bghj.json"),
    },
    EmbeddedEntry {
        id: "bgij",
        game_code: "BGIJ",
        json: include_str!("../data/bgij.json"),
    },
    EmbeddedEntry {
        id: "bgjj",
        game_code: "BGJJ",
        json: include_str!("../data/bgjj.json"),
    },
    EmbeddedEntry {
        id: "bgkj",
        game_code: "BGKJ",
        json: include_str!("../data/bgkj.json"),
    },
    EmbeddedEntry {
        id: "bgmj",
        game_code: "BGMJ",
        json: include_str!("../data/bgmj.json"),
    },
    EmbeddedEntry {
        id: "bgpj",
        game_code: "BGPJ",
        json: include_str!("../data/bgpj.json"),
    },
    EmbeddedEntry {
        id: "bgqe",
        game_code: "BGQE",
        json: include_str!("../data/bgqe.json"),
    },
    EmbeddedEntry {
        id: "bgsj",
        game_code: "BGSJ",
        json: include_str!("../data/bgsj.json"),
    },
    EmbeddedEntry {
        id: "bgte",
        game_code: "BGTE",
        json: include_str!("../data/bgte.json"),
    },
    EmbeddedEntry {
        id: "bgve",
        game_code: "BGVE",
        json: include_str!("../data/bgve.json"),
    },
    EmbeddedEntry {
        id: "bgwj",
        game_code: "BGWJ",
        json: include_str!("../data/bgwj.json"),
    },
    EmbeddedEntry {
        id: "bgxj",
        game_code: "BGXJ",
        json: include_str!("../data/bgxj.json"),
    },
    EmbeddedEntry {
        id: "bgyj",
        game_code: "BGYJ",
        json: include_str!("../data/bgyj.json"),
    },
    EmbeddedEntry {
        id: "bgze",
        game_code: "BGZE",
        json: include_str!("../data/bgze.json"),
    },
    EmbeddedEntry {
        id: "bh2j",
        game_code: "BH2J",
        json: include_str!("../data/bh2j.json"),
    },
    EmbeddedEntry {
        id: "bh3e",
        game_code: "BH3E",
        json: include_str!("../data/bh3e.json"),
    },
    EmbeddedEntry {
        id: "bh3p",
        game_code: "BH3P",
        json: include_str!("../data/bh3p.json"),
    },
    EmbeddedEntry {
        id: "bh4e",
        game_code: "BH4E",
        json: include_str!("../data/bh4e.json"),
    },
    EmbeddedEntry {
        id: "bh5e",
        game_code: "BH5E",
        json: include_str!("../data/bh5e.json"),
    },
    EmbeddedEntry {
        id: "bh6j",
        game_code: "BH6J",
        json: include_str!("../data/bh6j.json"),
    },
    EmbeddedEntry {
        id: "bh7e",
        game_code: "BH7E",
        json: include_str!("../data/bh7e.json"),
    },
    EmbeddedEntry {
        id: "bh8e",
        game_code: "BH8E",
        json: include_str!("../data/bh8e.json"),
    },
    EmbeddedEntry {
        id: "bh9e",
        game_code: "BH9E",
        json: include_str!("../data/bh9e.json"),
    },
    EmbeddedEntry {
        id: "bh9p",
        game_code: "BH9P",
        json: include_str!("../data/bh9p.json"),
    },
    EmbeddedEntry {
        id: "bhaj",
        game_code: "BHAJ",
        json: include_str!("../data/bhaj.json"),
    },
    EmbeddedEntry {
        id: "bhbe",
        game_code: "BHBE",
        json: include_str!("../data/bhbe.json"),
    },
    EmbeddedEntry {
        id: "bhbp",
        game_code: "BHBP",
        json: include_str!("../data/bhbp.json"),
    },
    EmbeddedEntry {
        id: "bhcj",
        game_code: "BHCJ",
        json: include_str!("../data/bhcj.json"),
    },
    EmbeddedEntry {
        id: "bhdj",
        game_code: "BHDJ",
        json: include_str!("../data/bhdj.json"),
    },
    EmbeddedEntry {
        id: "bhfj",
        game_code: "BHFJ",
        json: include_str!("../data/bhfj.json"),
    },
    EmbeddedEntry {
        id: "bhge",
        game_code: "BHGE",
        json: include_str!("../data/bhge.json"),
    },
    EmbeddedEntry {
        id: "bhhe",
        game_code: "BHHE",
        json: include_str!("../data/bhhe.json"),
    },
    EmbeddedEntry {
        id: "bhjp",
        game_code: "BHJP",
        json: include_str!("../data/bhjp.json"),
    },
    EmbeddedEntry {
        id: "bhle",
        game_code: "BHLE",
        json: include_str!("../data/bhle.json"),
    },
    EmbeddedEntry {
        id: "bhpe",
        game_code: "BHPE",
        json: include_str!("../data/bhpe.json"),
    },
    EmbeddedEntry {
        id: "bhpj",
        game_code: "BHPJ",
        json: include_str!("../data/bhpj.json"),
    },
    EmbeddedEntry {
        id: "bhrj",
        game_code: "BHRJ",
        json: include_str!("../data/bhrj.json"),
    },
    EmbeddedEntry {
        id: "bhsj",
        game_code: "BHSJ",
        json: include_str!("../data/bhsj.json"),
    },
    EmbeddedEntry {
        id: "bhte",
        game_code: "BHTE",
        json: include_str!("../data/bhte.json"),
    },
    EmbeddedEntry {
        id: "bhue",
        game_code: "BHUE",
        json: include_str!("../data/bhue.json"),
    },
    EmbeddedEntry {
        id: "bhve",
        game_code: "BHVE",
        json: include_str!("../data/bhve.json"),
    },
    EmbeddedEntry {
        id: "bhyj",
        game_code: "BHYJ",
        json: include_str!("../data/bhyj.json"),
    },
    EmbeddedEntry {
        id: "bi2j",
        game_code: "BI2J",
        json: include_str!("../data/bi2j.json"),
    },
    EmbeddedEntry {
        id: "bi3e",
        game_code: "BI3E",
        json: include_str!("../data/bi3e.json"),
    },
    EmbeddedEntry {
        id: "bi4e",
        game_code: "BI4E",
        json: include_str!("../data/bi4e.json"),
    },
    EmbeddedEntry {
        id: "bi7e",
        game_code: "BI7E",
        json: include_str!("../data/bi7e.json"),
    },
    EmbeddedEntry {
        id: "biae",
        game_code: "BIAE",
        json: include_str!("../data/biae.json"),
    },
    EmbeddedEntry {
        id: "biap",
        game_code: "BIAP",
        json: include_str!("../data/biap.json"),
    },
    EmbeddedEntry {
        id: "biee",
        game_code: "BIEE",
        json: include_str!("../data/biee.json"),
    },
    EmbeddedEntry {
        id: "bihe",
        game_code: "BIHE",
        json: include_str!("../data/bihe.json"),
    },
    EmbeddedEntry {
        id: "bihp",
        game_code: "BIHP",
        json: include_str!("../data/bihp.json"),
    },
    EmbeddedEntry {
        id: "biie",
        game_code: "BIIE",
        json: include_str!("../data/biie.json"),
    },
    EmbeddedEntry {
        id: "bije",
        game_code: "BIJE",
        json: include_str!("../data/bije.json"),
    },
    EmbeddedEntry {
        id: "bikj",
        game_code: "BIKJ",
        json: include_str!("../data/bikj.json"),
    },
    EmbeddedEntry {
        id: "bile",
        game_code: "BILE",
        json: include_str!("../data/bile.json"),
    },
    EmbeddedEntry {
        id: "bime",
        game_code: "BIME",
        json: include_str!("../data/bime.json"),
    },
    EmbeddedEntry {
        id: "bipj",
        game_code: "BIPJ",
        json: include_str!("../data/bipj.json"),
    },
    EmbeddedEntry {
        id: "birk",
        game_code: "BIRK",
        json: include_str!("../data/birk.json"),
    },
    EmbeddedEntry {
        id: "bisj",
        game_code: "BISJ",
        json: include_str!("../data/bisj.json"),
    },
    EmbeddedEntry {
        id: "bitj",
        game_code: "BITJ",
        json: include_str!("../data/bitj.json"),
    },
    EmbeddedEntry {
        id: "biwe",
        game_code: "BIWE",
        json: include_str!("../data/biwe.json"),
    },
    EmbeddedEntry {
        id: "bixj",
        game_code: "BIXJ",
        json: include_str!("../data/bixj.json"),
    },
    EmbeddedEntry {
        id: "biye",
        game_code: "BIYE",
        json: include_str!("../data/biye.json"),
    },
    EmbeddedEntry {
        id: "bj2e",
        game_code: "BJ2E",
        json: include_str!("../data/bj2e.json"),
    },
    EmbeddedEntry {
        id: "bj3j",
        game_code: "BJ3J",
        json: include_str!("../data/bj3j.json"),
    },
    EmbeddedEntry {
        id: "bjbe",
        game_code: "BJBE",
        json: include_str!("../data/bjbe.json"),
    },
    EmbeddedEntry {
        id: "bjbj",
        game_code: "BJBJ",
        json: include_str!("../data/bjbj.json"),
    },
    EmbeddedEntry {
        id: "bjcj",
        game_code: "BJCJ",
        json: include_str!("../data/bjcj.json"),
    },
    EmbeddedEntry {
        id: "bjdp",
        game_code: "BJDP",
        json: include_str!("../data/bjdp.json"),
    },
    EmbeddedEntry {
        id: "bjge",
        game_code: "BJGE",
        json: include_str!("../data/bjge.json"),
    },
    EmbeddedEntry {
        id: "bjhe",
        game_code: "BJHE",
        json: include_str!("../data/bjhe.json"),
    },
    EmbeddedEntry {
        id: "bjke",
        game_code: "BJKE",
        json: include_str!("../data/bjke.json"),
    },
    EmbeddedEntry {
        id: "bjle",
        game_code: "BJLE",
        json: include_str!("../data/bjle.json"),
    },
    EmbeddedEntry {
        id: "bjpp",
        game_code: "BJPP",
        json: include_str!("../data/bjpp.json"),
    },
    EmbeddedEntry {
        id: "bjue",
        game_code: "BJUE",
        json: include_str!("../data/bjue.json"),
    },
    EmbeddedEntry {
        id: "bjwe",
        game_code: "BJWE",
        json: include_str!("../data/bjwe.json"),
    },
    EmbeddedEntry {
        id: "bjxe",
        game_code: "BJXE",
        json: include_str!("../data/bjxe.json"),
    },
    EmbeddedEntry {
        id: "bjye",
        game_code: "BJYE",
        json: include_str!("../data/bjye.json"),
    },
    EmbeddedEntry {
        id: "bk2j",
        game_code: "BK2J",
        json: include_str!("../data/bk2j.json"),
    },
    EmbeddedEntry {
        id: "bk3j",
        game_code: "BK3J",
        json: include_str!("../data/bk3j.json"),
    },
    EmbeddedEntry {
        id: "bk4j",
        game_code: "BK4J",
        json: include_str!("../data/bk4j.json"),
    },
    EmbeddedEntry {
        id: "bk5j",
        game_code: "BK5J",
        json: include_str!("../data/bk5j.json"),
    },
    EmbeddedEntry {
        id: "bk6j",
        game_code: "BK6J",
        json: include_str!("../data/bk6j.json"),
    },
    EmbeddedEntry {
        id: "bk8j",
        game_code: "BK8J",
        json: include_str!("../data/bk8j.json"),
    },
    EmbeddedEntry {
        id: "bkaj",
        game_code: "BKAJ",
        json: include_str!("../data/bkaj.json"),
    },
    EmbeddedEntry {
        id: "bkbj",
        game_code: "BKBJ",
        json: include_str!("../data/bkbj.json"),
    },
    EmbeddedEntry {
        id: "bkcj",
        game_code: "BKCJ",
        json: include_str!("../data/bkcj.json"),
    },
    EmbeddedEntry {
        id: "bkdj",
        game_code: "BKDJ",
        json: include_str!("../data/bkdj.json"),
    },
    EmbeddedEntry {
        id: "bkej",
        game_code: "BKEJ",
        json: include_str!("../data/bkej.json"),
    },
    EmbeddedEntry {
        id: "bkfe",
        game_code: "BKFE",
        json: include_str!("../data/bkfe.json"),
    },
    EmbeddedEntry {
        id: "bkfx",
        game_code: "BKFX",
        json: include_str!("../data/bkfx.json"),
    },
    EmbeddedEntry {
        id: "bkgj",
        game_code: "BKGJ",
        json: include_str!("../data/bkgj.json"),
    },
    EmbeddedEntry {
        id: "bkhe",
        game_code: "BKHE",
        json: include_str!("../data/bkhe.json"),
    },
    EmbeddedEntry {
        id: "bkhp",
        game_code: "BKHP",
        json: include_str!("../data/bkhp.json"),
    },
    EmbeddedEntry {
        id: "bkij",
        game_code: "BKIJ",
        json: include_str!("../data/bkij.json"),
    },
    EmbeddedEntry {
        id: "bkjj",
        game_code: "BKJJ",
        json: include_str!("../data/bkjj.json"),
    },
    EmbeddedEntry {
        id: "bkkj",
        game_code: "BKKJ",
        json: include_str!("../data/bkkj.json"),
    },
    EmbeddedEntry {
        id: "bkme",
        game_code: "BKME",
        json: include_str!("../data/bkme.json"),
    },
    EmbeddedEntry {
        id: "bkoj",
        game_code: "BKOJ",
        json: include_str!("../data/bkoj.json"),
    },
    EmbeddedEntry {
        id: "bkpj",
        game_code: "BKPJ",
        json: include_str!("../data/bkpj.json"),
    },
    EmbeddedEntry {
        id: "bkqe",
        game_code: "BKQE",
        json: include_str!("../data/bkqe.json"),
    },
    EmbeddedEntry {
        id: "bkqp",
        game_code: "BKQP",
        json: include_str!("../data/bkqp.json"),
    },
    EmbeddedEntry {
        id: "bkrj",
        game_code: "BKRJ",
        json: include_str!("../data/bkrj.json"),
    },
    EmbeddedEntry {
        id: "bksj",
        game_code: "BKSJ",
        json: include_str!("../data/bksj.json"),
    },
    EmbeddedEntry {
        id: "bkte",
        game_code: "BKTE",
        json: include_str!("../data/bkte.json"),
    },
    EmbeddedEntry {
        id: "bktp",
        game_code: "BKTP",
        json: include_str!("../data/bktp.json"),
    },
    EmbeddedEntry {
        id: "bkuj",
        game_code: "BKUJ",
        json: include_str!("../data/bkuj.json"),
    },
    EmbeddedEntry {
        id: "bkvj",
        game_code: "BKVJ",
        json: include_str!("../data/bkvj.json"),
    },
    EmbeddedEntry {
        id: "bkwe",
        game_code: "BKWE",
        json: include_str!("../data/bkwe.json"),
    },
    EmbeddedEntry {
        id: "bkze",
        game_code: "BKZE",
        json: include_str!("../data/bkze.json"),
    },
    EmbeddedEntry {
        id: "bl2e",
        game_code: "BL2E",
        json: include_str!("../data/bl2e.json"),
    },
    EmbeddedEntry {
        id: "bl3e",
        game_code: "BL3E",
        json: include_str!("../data/bl3e.json"),
    },
    EmbeddedEntry {
        id: "bl4e",
        game_code: "BL4E",
        json: include_str!("../data/bl4e.json"),
    },
    EmbeddedEntry {
        id: "bl7e",
        game_code: "BL7E",
        json: include_str!("../data/bl7e.json"),
    },
    EmbeddedEntry {
        id: "bl8e",
        game_code: "BL8E",
        json: include_str!("../data/bl8e.json"),
    },
    EmbeddedEntry {
        id: "bl9e",
        game_code: "BL9E",
        json: include_str!("../data/bl9e.json"),
    },
    EmbeddedEntry {
        id: "blbx",
        game_code: "BLBX",
        json: include_str!("../data/blbx.json"),
    },
    EmbeddedEntry {
        id: "blce",
        game_code: "BLCE",
        json: include_str!("../data/blce.json"),
    },
    EmbeddedEntry {
        id: "blcp",
        game_code: "BLCP",
        json: include_str!("../data/blcp.json"),
    },
    EmbeddedEntry {
        id: "bldp",
        game_code: "BLDP",
        json: include_str!("../data/bldp.json"),
    },
    EmbeddedEntry {
        id: "blej",
        game_code: "BLEJ",
        json: include_str!("../data/blej.json"),
    },
    EmbeddedEntry {
        id: "blfe",
        game_code: "BLFE",
        json: include_str!("../data/blfe.json"),
    },
    EmbeddedEntry {
        id: "blij",
        game_code: "BLIJ",
        json: include_str!("../data/blij.json"),
    },
    EmbeddedEntry {
        id: "bljj",
        game_code: "BLJJ",
        json: include_str!("../data/bljj.json"),
    },
    EmbeddedEntry {
        id: "blke",
        game_code: "BLKE",
        json: include_str!("../data/blke.json"),
    },
    EmbeddedEntry {
        id: "blme",
        game_code: "BLME",
        json: include_str!("../data/blme.json"),
    },
    EmbeddedEntry {
        id: "blne",
        game_code: "BLNE",
        json: include_str!("../data/blne.json"),
    },
    EmbeddedEntry {
        id: "bloe",
        game_code: "BLOE",
        json: include_str!("../data/bloe.json"),
    },
    EmbeddedEntry {
        id: "blpp",
        game_code: "BLPP",
        json: include_str!("../data/blpp.json"),
    },
    EmbeddedEntry {
        id: "blqp",
        game_code: "BLQP",
        json: include_str!("../data/blqp.json"),
    },
    EmbeddedEntry {
        id: "blre",
        game_code: "BLRE",
        json: include_str!("../data/blre.json"),
    },
    EmbeddedEntry {
        id: "blrj",
        game_code: "BLRJ",
        json: include_str!("../data/blrj.json"),
    },
    EmbeddedEntry {
        id: "blse",
        game_code: "BLSE",
        json: include_str!("../data/blse.json"),
    },
    EmbeddedEntry {
        id: "blsp",
        game_code: "BLSP",
        json: include_str!("../data/blsp.json"),
    },
    EmbeddedEntry {
        id: "blte",
        game_code: "BLTE",
        json: include_str!("../data/blte.json"),
    },
    EmbeddedEntry {
        id: "blvj",
        game_code: "BLVJ",
        json: include_str!("../data/blvj.json"),
    },
    EmbeddedEntry {
        id: "blwe",
        game_code: "BLWE",
        json: include_str!("../data/blwe.json"),
    },
    EmbeddedEntry {
        id: "blxp",
        game_code: "BLXP",
        json: include_str!("../data/blxp.json"),
    },
    EmbeddedEntry {
        id: "blye",
        game_code: "BLYE",
        json: include_str!("../data/blye.json"),
    },
    EmbeddedEntry {
        id: "blyx",
        game_code: "BLYX",
        json: include_str!("../data/blyx.json"),
    },
    EmbeddedEntry {
        id: "bm2j",
        game_code: "BM2J",
        json: include_str!("../data/bm2j.json"),
    },
    EmbeddedEntry {
        id: "bm3j",
        game_code: "BM3J",
        json: include_str!("../data/bm3j.json"),
    },
    EmbeddedEntry {
        id: "bm4j",
        game_code: "BM4J",
        json: include_str!("../data/bm4j.json"),
    },
    EmbeddedEntry {
        id: "bm5e",
        game_code: "BM5E",
        json: include_str!("../data/bm5e.json"),
    },
    EmbeddedEntry {
        id: "bm7e",
        game_code: "BM7E",
        json: include_str!("../data/bm7e.json"),
    },
    EmbeddedEntry {
        id: "bm8j",
        game_code: "BM8J",
        json: include_str!("../data/bm8j.json"),
    },
    EmbeddedEntry {
        id: "bm9j",
        game_code: "BM9J",
        json: include_str!("../data/bm9j.json"),
    },
    EmbeddedEntry {
        id: "bmaj",
        game_code: "BMAJ",
        json: include_str!("../data/bmaj.json"),
    },
    EmbeddedEntry {
        id: "bmbe",
        game_code: "BMBE",
        json: include_str!("../data/bmbe.json"),
    },
    EmbeddedEntry {
        id: "bmde",
        game_code: "BMDE",
        json: include_str!("../data/bmde.json"),
    },
    EmbeddedEntry {
        id: "bmee",
        game_code: "BMEE",
        json: include_str!("../data/bmee.json"),
    },
    EmbeddedEntry {
        id: "bmep",
        game_code: "BMEP",
        json: include_str!("../data/bmep.json"),
    },
    EmbeddedEntry {
        id: "bmfe",
        game_code: "BMFE",
        json: include_str!("../data/bmfe.json"),
    },
    EmbeddedEntry {
        id: "bmge",
        game_code: "BMGE",
        json: include_str!("../data/bmge.json"),
    },
    EmbeddedEntry {
        id: "bmgu",
        game_code: "BMGU",
        json: include_str!("../data/bmgu.json"),
    },
    EmbeddedEntry {
        id: "bmhe",
        game_code: "BMHE",
        json: include_str!("../data/bmhe.json"),
    },
    EmbeddedEntry {
        id: "bmhj",
        game_code: "BMHJ",
        json: include_str!("../data/bmhj.json"),
    },
    EmbeddedEntry {
        id: "bmij",
        game_code: "BMIJ",
        json: include_str!("../data/bmij.json"),
    },
    EmbeddedEntry {
        id: "bmjj",
        game_code: "BMJJ",
        json: include_str!("../data/bmjj.json"),
    },
    EmbeddedEntry {
        id: "bmkj",
        game_code: "BMKJ",
        json: include_str!("../data/bmkj.json"),
    },
    EmbeddedEntry {
        id: "bmle",
        game_code: "BMLE",
        json: include_str!("../data/bmle.json"),
    },
    EmbeddedEntry {
        id: "bmme",
        game_code: "BMME",
        json: include_str!("../data/bmme.json"),
    },
    EmbeddedEntry {
        id: "bmoj",
        game_code: "BMOJ",
        json: include_str!("../data/bmoj.json"),
    },
    EmbeddedEntry {
        id: "bmpj",
        game_code: "BMPJ",
        json: include_str!("../data/bmpj.json"),
    },
    EmbeddedEntry {
        id: "bmqe",
        game_code: "BMQE",
        json: include_str!("../data/bmqe.json"),
    },
    EmbeddedEntry {
        id: "bmrj",
        game_code: "BMRJ",
        json: include_str!("../data/bmrj.json"),
    },
    EmbeddedEntry {
        id: "bmte",
        game_code: "BMTE",
        json: include_str!("../data/bmte.json"),
    },
    EmbeddedEntry {
        id: "bmve",
        game_code: "BMVE",
        json: include_str!("../data/bmve.json"),
    },
    EmbeddedEntry {
        id: "bmwj",
        game_code: "BMWJ",
        json: include_str!("../data/bmwj.json"),
    },
    EmbeddedEntry {
        id: "bmxe",
        game_code: "BMXE",
        json: include_str!("../data/bmxe.json"),
    },
    EmbeddedEntry {
        id: "bmxp",
        game_code: "BMXP",
        json: include_str!("../data/bmxp.json"),
    },
    EmbeddedEntry {
        id: "bmyj",
        game_code: "BMYJ",
        json: include_str!("../data/bmyj.json"),
    },
    EmbeddedEntry {
        id: "bmzp",
        game_code: "BMZP",
        json: include_str!("../data/bmzp.json"),
    },
    EmbeddedEntry {
        id: "bn2e",
        game_code: "BN2E",
        json: include_str!("../data/bn2e.json"),
    },
    EmbeddedEntry {
        id: "bn4j",
        game_code: "BN4J",
        json: include_str!("../data/bn4j.json"),
    },
    EmbeddedEntry {
        id: "bn7e",
        game_code: "BN7E",
        json: include_str!("../data/bn7e.json"),
    },
    EmbeddedEntry {
        id: "bn9e",
        game_code: "BN9E",
        json: include_str!("../data/bn9e.json"),
    },
    EmbeddedEntry {
        id: "bnbe",
        game_code: "BNBE",
        json: include_str!("../data/bnbe.json"),
    },
    EmbeddedEntry {
        id: "bnce",
        game_code: "BNCE",
        json: include_str!("../data/bnce.json"),
    },
    EmbeddedEntry {
        id: "bnfe",
        game_code: "BNFE",
        json: include_str!("../data/bnfe.json"),
    },
    EmbeddedEntry {
        id: "bngj",
        game_code: "BNGJ",
        json: include_str!("../data/bngj.json"),
    },
    EmbeddedEntry {
        id: "bnjj",
        game_code: "BNJJ",
        json: include_str!("../data/bnjj.json"),
    },
    EmbeddedEntry {
        id: "bnmj",
        game_code: "BNMJ",
        json: include_str!("../data/bnmj.json"),
    },
    EmbeddedEntry {
        id: "bnrj",
        game_code: "BNRJ",
        json: include_str!("../data/bnrj.json"),
    },
    EmbeddedEntry {
        id: "bnse",
        game_code: "BNSE",
        json: include_str!("../data/bnse.json"),
    },
    EmbeddedEntry {
        id: "bnte",
        game_code: "BNTE",
        json: include_str!("../data/bnte.json"),
    },
    EmbeddedEntry {
        id: "bntp",
        game_code: "BNTP",
        json: include_str!("../data/bntp.json"),
    },
    EmbeddedEntry {
        id: "bnve",
        game_code: "BNVE",
        json: include_str!("../data/bnve.json"),
    },
    EmbeddedEntry {
        id: "bnvp",
        game_code: "BNVP",
        json: include_str!("../data/bnvp.json"),
    },
    EmbeddedEntry {
        id: "bnwe",
        game_code: "BNWE",
        json: include_str!("../data/bnwe.json"),
    },
    EmbeddedEntry {
        id: "bnyj",
        game_code: "BNYJ",
        json: include_str!("../data/bnyj.json"),
    },
    EmbeddedEntry {
        id: "bo2j",
        game_code: "BO2J",
        json: include_str!("../data/bo2j.json"),
    },
    EmbeddedEntry {
        id: "bo3j",
        game_code: "BO3J",
        json: include_str!("../data/bo3j.json"),
    },
    EmbeddedEntry {
        id: "bo5j",
        game_code: "BO5J",
        json: include_str!("../data/bo5j.json"),
    },
    EmbeddedEntry {
        id: "bo8k",
        game_code: "BO8K",
        json: include_str!("../data/bo8k.json"),
    },
    EmbeddedEntry {
        id: "boae",
        game_code: "BOAE",
        json: include_str!("../data/boae.json"),
    },
    EmbeddedEntry {
        id: "bobj",
        game_code: "BOBJ",
        json: include_str!("../data/bobj.json"),
    },
    EmbeddedEntry {
        id: "boce",
        game_code: "BOCE",
        json: include_str!("../data/boce.json"),
    },
    EmbeddedEntry {
        id: "bojj",
        game_code: "BOJJ",
        json: include_str!("../data/bojj.json"),
    },
    EmbeddedEntry {
        id: "bomj",
        game_code: "BOMJ",
        json: include_str!("../data/bomj.json"),
    },
    EmbeddedEntry {
        id: "bone",
        game_code: "BONE",
        json: include_str!("../data/bone.json"),
    },
    EmbeddedEntry {
        id: "bopj",
        game_code: "BOPJ",
        json: include_str!("../data/bopj.json"),
    },
    EmbeddedEntry {
        id: "bosj",
        game_code: "BOSJ",
        json: include_str!("../data/bosj.json"),
    },
    EmbeddedEntry {
        id: "bovj",
        game_code: "BOVJ",
        json: include_str!("../data/bovj.json"),
    },
    EmbeddedEntry {
        id: "boxp",
        game_code: "BOXP",
        json: include_str!("../data/boxp.json"),
    },
    EmbeddedEntry {
        id: "bp3j",
        game_code: "BP3J",
        json: include_str!("../data/bp3j.json"),
    },
    EmbeddedEntry {
        id: "bp4p",
        game_code: "BP4P",
        json: include_str!("../data/bp4p.json"),
    },
    EmbeddedEntry {
        id: "bp5p",
        game_code: "BP5P",
        json: include_str!("../data/bp5p.json"),
    },
    EmbeddedEntry {
        id: "bp6j",
        game_code: "BP6J",
        json: include_str!("../data/bp6j.json"),
    },
    EmbeddedEntry {
        id: "bp7j",
        game_code: "BP7J",
        json: include_str!("../data/bp7j.json"),
    },
    EmbeddedEntry {
        id: "bpae",
        game_code: "BPAE",
        json: include_str!("../data/bpae.json"),
    },
    EmbeddedEntry {
        id: "bpap",
        game_code: "BPAP",
        json: include_str!("../data/bpap.json"),
    },
    EmbeddedEntry {
        id: "bpbj",
        game_code: "BPBJ",
        json: include_str!("../data/bpbj.json"),
    },
    EmbeddedEntry {
        id: "bpce",
        game_code: "BPCE",
        json: include_str!("../data/bpce.json"),
    },
    EmbeddedEntry {
        id: "bpdj",
        game_code: "BPDJ",
        json: include_str!("../data/bpdj.json"),
    },
    EmbeddedEntry {
        id: "bpee",
        game_code: "BPEE",
        json: include_str!("../data/bpee.json"),
    },
    EmbeddedEntry {
        id: "bpfj",
        game_code: "BPFJ",
        json: include_str!("../data/bpfj.json"),
    },
    EmbeddedEntry {
        id: "bpfp",
        game_code: "BPFP",
        json: include_str!("../data/bpfp.json"),
    },
    EmbeddedEntry {
        id: "bpge",
        game_code: "BPGE",
        json: include_str!("../data/bpge.json"),
    },
    EmbeddedEntry {
        id: "bphe",
        game_code: "BPHE",
        json: include_str!("../data/bphe.json"),
    },
    EmbeddedEntry {
        id: "bpie",
        game_code: "BPIE",
        json: include_str!("../data/bpie.json"),
    },
    EmbeddedEntry {
        id: "bpje",
        game_code: "BPJE",
        json: include_str!("../data/bpje.json"),
    },
    EmbeddedEntry {
        id: "bpkp",
        game_code: "BPKP",
        json: include_str!("../data/bpkp.json"),
    },
    EmbeddedEntry {
        id: "bpmp",
        game_code: "BPMP",
        json: include_str!("../data/bpmp.json"),
    },
    EmbeddedEntry {
        id: "bpnj",
        game_code: "BPNJ",
        json: include_str!("../data/bpnj.json"),
    },
    EmbeddedEntry {
        id: "bppe",
        game_code: "BPPE",
        json: include_str!("../data/bppe.json"),
    },
    EmbeddedEntry {
        id: "bpqj",
        game_code: "BPQJ",
        json: include_str!("../data/bpqj.json"),
    },
    EmbeddedEntry {
        id: "bpre",
        game_code: "BPRE",
        json: include_str!("../data/bpre.json"),
    },
    EmbeddedEntry {
        id: "bpsj",
        game_code: "BPSJ",
        json: include_str!("../data/bpsj.json"),
    },
    EmbeddedEntry {
        id: "bpte",
        game_code: "BPTE",
        json: include_str!("../data/bpte.json"),
    },
    EmbeddedEntry {
        id: "bpue",
        game_code: "BPUE",
        json: include_str!("../data/bpue.json"),
    },
    EmbeddedEntry {
        id: "bpvp",
        game_code: "BPVP",
        json: include_str!("../data/bpvp.json"),
    },
    EmbeddedEntry {
        id: "bpxe",
        game_code: "BPXE",
        json: include_str!("../data/bpxe.json"),
    },
    EmbeddedEntry {
        id: "bpye",
        game_code: "BPYE",
        json: include_str!("../data/bpye.json"),
    },
    EmbeddedEntry {
        id: "bpzj",
        game_code: "BPZJ",
        json: include_str!("../data/bpzj.json"),
    },
    EmbeddedEntry {
        id: "bq3e",
        game_code: "BQ3E",
        json: include_str!("../data/bq3e.json"),
    },
    EmbeddedEntry {
        id: "bq4e",
        game_code: "BQ4E",
        json: include_str!("../data/bq4e.json"),
    },
    EmbeddedEntry {
        id: "bq4p",
        game_code: "BQ4P",
        json: include_str!("../data/bq4p.json"),
    },
    EmbeddedEntry {
        id: "bq7e",
        game_code: "BQ7E",
        json: include_str!("../data/bq7e.json"),
    },
    EmbeddedEntry {
        id: "bq7p",
        game_code: "BQ7P",
        json: include_str!("../data/bq7p.json"),
    },
    EmbeddedEntry {
        id: "bq9q",
        game_code: "BQ9Q",
        json: include_str!("../data/bq9q.json"),
    },
    EmbeddedEntry {
        id: "bqaj",
        game_code: "BQAJ",
        json: include_str!("../data/bqaj.json"),
    },
    EmbeddedEntry {
        id: "bqbj",
        game_code: "BQBJ",
        json: include_str!("../data/bqbj.json"),
    },
    EmbeddedEntry {
        id: "bqce",
        game_code: "BQCE",
        json: include_str!("../data/bqce.json"),
    },
    EmbeddedEntry {
        id: "bqkj",
        game_code: "BQKJ",
        json: include_str!("../data/bqkj.json"),
    },
    EmbeddedEntry {
        id: "bqmj",
        game_code: "BQMJ",
        json: include_str!("../data/bqmj.json"),
    },
    EmbeddedEntry {
        id: "bqne",
        game_code: "BQNE",
        json: include_str!("../data/bqne.json"),
    },
    EmbeddedEntry {
        id: "bqnp",
        game_code: "BQNP",
        json: include_str!("../data/bqnp.json"),
    },
    EmbeddedEntry {
        id: "bqpe",
        game_code: "BQPE",
        json: include_str!("../data/bqpe.json"),
    },
    EmbeddedEntry {
        id: "bqqe",
        game_code: "BQQE",
        json: include_str!("../data/bqqe.json"),
    },
    EmbeddedEntry {
        id: "bqsj",
        game_code: "BQSJ",
        json: include_str!("../data/bqsj.json"),
    },
    EmbeddedEntry {
        id: "bqtp",
        game_code: "BQTP",
        json: include_str!("../data/bqtp.json"),
    },
    EmbeddedEntry {
        id: "bqve",
        game_code: "BQVE",
        json: include_str!("../data/bqve.json"),
    },
    EmbeddedEntry {
        id: "bqvp",
        game_code: "BQVP",
        json: include_str!("../data/bqvp.json"),
    },
    EmbeddedEntry {
        id: "bqxe",
        game_code: "BQXE",
        json: include_str!("../data/bqxe.json"),
    },
    EmbeddedEntry {
        id: "bqyd",
        game_code: "BQYD",
        json: include_str!("../data/bqyd.json"),
    },
    EmbeddedEntry {
        id: "bqye",
        game_code: "BQYE",
        json: include_str!("../data/bqye.json"),
    },
    EmbeddedEntry {
        id: "bqze",
        game_code: "BQZE",
        json: include_str!("../data/bqze.json"),
    },
    EmbeddedEntry {
        id: "br2e",
        game_code: "BR2E",
        json: include_str!("../data/br2e.json"),
    },
    EmbeddedEntry {
        id: "br4j",
        game_code: "BR4J",
        json: include_str!("../data/br4j.json"),
    },
    EmbeddedEntry {
        id: "br5e",
        game_code: "BR5E",
        json: include_str!("../data/br5e.json"),
    },
    EmbeddedEntry {
        id: "br6e",
        game_code: "BR6E",
        json: include_str!("../data/br6e.json"),
    },
    EmbeddedEntry {
        id: "br8e",
        game_code: "BR8E",
        json: include_str!("../data/br8e.json"),
    },
    EmbeddedEntry {
        id: "br9j",
        game_code: "BR9J",
        json: include_str!("../data/br9j.json"),
    },
    EmbeddedEntry {
        id: "brae",
        game_code: "BRAE",
        json: include_str!("../data/brae.json"),
    },
    EmbeddedEntry {
        id: "brap",
        game_code: "BRAP",
        json: include_str!("../data/brap.json"),
    },
    EmbeddedEntry {
        id: "brbe",
        game_code: "BRBE",
        json: include_str!("../data/brbe.json"),
    },
    EmbeddedEntry {
        id: "bree",
        game_code: "BREE",
        json: include_str!("../data/bree.json"),
    },
    EmbeddedEntry {
        id: "brfe",
        game_code: "BRFE",
        json: include_str!("../data/brfe.json"),
    },
    EmbeddedEntry {
        id: "brge",
        game_code: "BRGE",
        json: include_str!("../data/brge.json"),
    },
    EmbeddedEntry {
        id: "brhe",
        game_code: "BRHE",
        json: include_str!("../data/brhe.json"),
    },
    EmbeddedEntry {
        id: "brhp",
        game_code: "BRHP",
        json: include_str!("../data/brhp.json"),
    },
    EmbeddedEntry {
        id: "brij",
        game_code: "BRIJ",
        json: include_str!("../data/brij.json"),
    },
    EmbeddedEntry {
        id: "brke",
        game_code: "BRKE",
        json: include_str!("../data/brke.json"),
    },
    EmbeddedEntry {
        id: "brle",
        game_code: "BRLE",
        json: include_str!("../data/brle.json"),
    },
    EmbeddedEntry {
        id: "brme",
        game_code: "BRME",
        json: include_str!("../data/brme.json"),
    },
    EmbeddedEntry {
        id: "brnj",
        game_code: "BRNJ",
        json: include_str!("../data/brnj.json"),
    },
    EmbeddedEntry {
        id: "brpj",
        game_code: "BRPJ",
        json: include_str!("../data/brpj.json"),
    },
    EmbeddedEntry {
        id: "brre",
        game_code: "BRRE",
        json: include_str!("../data/brre.json"),
    },
    EmbeddedEntry {
        id: "brte",
        game_code: "BRTE",
        json: include_str!("../data/brte.json"),
    },
    EmbeddedEntry {
        id: "brtp",
        game_code: "BRTP",
        json: include_str!("../data/brtp.json"),
    },
    EmbeddedEntry {
        id: "brve",
        game_code: "BRVE",
        json: include_str!("../data/brve.json"),
    },
    EmbeddedEntry {
        id: "brxj",
        game_code: "BRXJ",
        json: include_str!("../data/brxj.json"),
    },
    EmbeddedEntry {
        id: "brye",
        game_code: "BRYE",
        json: include_str!("../data/brye.json"),
    },
    EmbeddedEntry {
        id: "bryp",
        game_code: "BRYP",
        json: include_str!("../data/bryp.json"),
    },
    EmbeddedEntry {
        id: "bs3j",
        game_code: "BS3J",
        json: include_str!("../data/bs3j.json"),
    },
    EmbeddedEntry {
        id: "bs4j",
        game_code: "BS4J",
        json: include_str!("../data/bs4j.json"),
    },
    EmbeddedEntry {
        id: "bs5j",
        game_code: "BS5J",
        json: include_str!("../data/bs5j.json"),
    },
    EmbeddedEntry {
        id: "bs6e",
        game_code: "BS6E",
        json: include_str!("../data/bs6e.json"),
    },
    EmbeddedEntry {
        id: "bs7e",
        game_code: "BS7E",
        json: include_str!("../data/bs7e.json"),
    },
    EmbeddedEntry {
        id: "bs8j",
        game_code: "BS8J",
        json: include_str!("../data/bs8j.json"),
    },
    EmbeddedEntry {
        id: "bsaj",
        game_code: "BSAJ",
        json: include_str!("../data/bsaj.json"),
    },
    EmbeddedEntry {
        id: "bsbe",
        game_code: "BSBE",
        json: include_str!("../data/bsbe.json"),
    },
    EmbeddedEntry {
        id: "bsee",
        game_code: "BSEE",
        json: include_str!("../data/bsee.json"),
    },
    EmbeddedEntry {
        id: "bsfj",
        game_code: "BSFJ",
        json: include_str!("../data/bsfj.json"),
    },
    EmbeddedEntry {
        id: "bsgj",
        game_code: "BSGJ",
        json: include_str!("../data/bsgj.json"),
    },
    EmbeddedEntry {
        id: "bshj",
        game_code: "BSHJ",
        json: include_str!("../data/bshj.json"),
    },
    EmbeddedEntry {
        id: "bsie",
        game_code: "BSIE",
        json: include_str!("../data/bsie.json"),
    },
    EmbeddedEntry {
        id: "bske",
        game_code: "BSKE",
        json: include_str!("../data/bske.json"),
    },
    EmbeddedEntry {
        id: "bskj",
        game_code: "BSKJ",
        json: include_str!("../data/bskj.json"),
    },
    EmbeddedEntry {
        id: "bsle",
        game_code: "BSLE",
        json: include_str!("../data/bsle.json"),
    },
    EmbeddedEntry {
        id: "bslp",
        game_code: "BSLP",
        json: include_str!("../data/bslp.json"),
    },
    EmbeddedEntry {
        id: "bsme",
        game_code: "BSME",
        json: include_str!("../data/bsme.json"),
    },
    EmbeddedEntry {
        id: "bsmp",
        game_code: "BSMP",
        json: include_str!("../data/bsmp.json"),
    },
    EmbeddedEntry {
        id: "bsoe",
        game_code: "BSOE",
        json: include_str!("../data/bsoe.json"),
    },
    EmbeddedEntry {
        id: "bsop",
        game_code: "BSOP",
        json: include_str!("../data/bsop.json"),
    },
    EmbeddedEntry {
        id: "bspe",
        game_code: "BSPE",
        json: include_str!("../data/bspe.json"),
    },
    EmbeddedEntry {
        id: "bsre",
        game_code: "BSRE",
        json: include_str!("../data/bsre.json"),
    },
    EmbeddedEntry {
        id: "bste",
        game_code: "BSTE",
        json: include_str!("../data/bste.json"),
    },
    EmbeddedEntry {
        id: "bsue",
        game_code: "BSUE",
        json: include_str!("../data/bsue.json"),
    },
    EmbeddedEntry {
        id: "bsxe",
        game_code: "BSXE",
        json: include_str!("../data/bsxe.json"),
    },
    EmbeddedEntry {
        id: "bsyj",
        game_code: "BSYJ",
        json: include_str!("../data/bsyj.json"),
    },
    EmbeddedEntry {
        id: "bt2e",
        game_code: "BT2E",
        json: include_str!("../data/bt2e.json"),
    },
    EmbeddedEntry {
        id: "bt2p",
        game_code: "BT2P",
        json: include_str!("../data/bt2p.json"),
    },
    EmbeddedEntry {
        id: "bt3j",
        game_code: "BT3J",
        json: include_str!("../data/bt3j.json"),
    },
    EmbeddedEntry {
        id: "bt4e",
        game_code: "BT4E",
        json: include_str!("../data/bt4e.json"),
    },
    EmbeddedEntry {
        id: "bt6e",
        game_code: "BT6E",
        json: include_str!("../data/bt6e.json"),
    },
    EmbeddedEntry {
        id: "bt6p",
        game_code: "BT6P",
        json: include_str!("../data/bt6p.json"),
    },
    EmbeddedEntry {
        id: "bt8e",
        game_code: "BT8E",
        json: include_str!("../data/bt8e.json"),
    },
    EmbeddedEntry {
        id: "bt9e",
        game_code: "BT9E",
        json: include_str!("../data/bt9e.json"),
    },
    EmbeddedEntry {
        id: "bt9x",
        game_code: "BT9X",
        json: include_str!("../data/bt9x.json"),
    },
    EmbeddedEntry {
        id: "btae",
        game_code: "BTAE",
        json: include_str!("../data/btae.json"),
    },
    EmbeddedEntry {
        id: "btde",
        game_code: "BTDE",
        json: include_str!("../data/btde.json"),
    },
    EmbeddedEntry {
        id: "btdj",
        game_code: "BTDJ",
        json: include_str!("../data/btdj.json"),
    },
    EmbeddedEntry {
        id: "btee",
        game_code: "BTEE",
        json: include_str!("../data/btee.json"),
    },
    EmbeddedEntry {
        id: "btfj",
        game_code: "BTFJ",
        json: include_str!("../data/btfj.json"),
    },
    EmbeddedEntry {
        id: "btge",
        game_code: "BTGE",
        json: include_str!("../data/btge.json"),
    },
    EmbeddedEntry {
        id: "btgp",
        game_code: "BTGP",
        json: include_str!("../data/btgp.json"),
    },
    EmbeddedEntry {
        id: "btij",
        game_code: "BTIJ",
        json: include_str!("../data/btij.json"),
    },
    EmbeddedEntry {
        id: "btje",
        game_code: "BTJE",
        json: include_str!("../data/btje.json"),
    },
    EmbeddedEntry {
        id: "btlj",
        game_code: "BTLJ",
        json: include_str!("../data/btlj.json"),
    },
    EmbeddedEntry {
        id: "btme",
        game_code: "BTME",
        json: include_str!("../data/btme.json"),
    },
    EmbeddedEntry {
        id: "btne",
        game_code: "BTNE",
        json: include_str!("../data/btne.json"),
    },
    EmbeddedEntry {
        id: "btnp",
        game_code: "BTNP",
        json: include_str!("../data/btnp.json"),
    },
    EmbeddedEntry {
        id: "btoe",
        game_code: "BTOE",
        json: include_str!("../data/btoe.json"),
    },
    EmbeddedEntry {
        id: "btqj",
        game_code: "BTQJ",
        json: include_str!("../data/btqj.json"),
    },
    EmbeddedEntry {
        id: "btre",
        game_code: "BTRE",
        json: include_str!("../data/btre.json"),
    },
    EmbeddedEntry {
        id: "btrj",
        game_code: "BTRJ",
        json: include_str!("../data/btrj.json"),
    },
    EmbeddedEntry {
        id: "bttj",
        game_code: "BTTJ",
        json: include_str!("../data/bttj.json"),
    },
    EmbeddedEntry {
        id: "btue",
        game_code: "BTUE",
        json: include_str!("../data/btue.json"),
    },
    EmbeddedEntry {
        id: "btve",
        game_code: "BTVE",
        json: include_str!("../data/btve.json"),
    },
    EmbeddedEntry {
        id: "btwe",
        game_code: "BTWE",
        json: include_str!("../data/btwe.json"),
    },
    EmbeddedEntry {
        id: "btye",
        game_code: "BTYE",
        json: include_str!("../data/btye.json"),
    },
    EmbeddedEntry {
        id: "btze",
        game_code: "BTZE",
        json: include_str!("../data/btze.json"),
    },
    EmbeddedEntry {
        id: "bu2e",
        game_code: "BU2E",
        json: include_str!("../data/bu2e.json"),
    },
    EmbeddedEntry {
        id: "bu6j",
        game_code: "BU6J",
        json: include_str!("../data/bu6j.json"),
    },
    EmbeddedEntry {
        id: "bu7e",
        game_code: "BU7E",
        json: include_str!("../data/bu7e.json"),
    },
    EmbeddedEntry {
        id: "bu7p",
        game_code: "BU7P",
        json: include_str!("../data/bu7p.json"),
    },
    EmbeddedEntry {
        id: "buae",
        game_code: "BUAE",
        json: include_str!("../data/buae.json"),
    },
    EmbeddedEntry {
        id: "buce",
        game_code: "BUCE",
        json: include_str!("../data/buce.json"),
    },
    EmbeddedEntry {
        id: "budj",
        game_code: "BUDJ",
        json: include_str!("../data/budj.json"),
    },
    EmbeddedEntry {
        id: "buee",
        game_code: "BUEE",
        json: include_str!("../data/buee.json"),
    },
    EmbeddedEntry {
        id: "bufe",
        game_code: "BUFE",
        json: include_str!("../data/bufe.json"),
    },
    EmbeddedEntry {
        id: "buhj",
        game_code: "BUHJ",
        json: include_str!("../data/buhj.json"),
    },
    EmbeddedEntry {
        id: "bule",
        game_code: "BULE",
        json: include_str!("../data/bule.json"),
    },
    EmbeddedEntry {
        id: "bulp",
        game_code: "BULP",
        json: include_str!("../data/bulp.json"),
    },
    EmbeddedEntry {
        id: "buoe",
        game_code: "BUOE",
        json: include_str!("../data/buoe.json"),
    },
    EmbeddedEntry {
        id: "bure",
        game_code: "BURE",
        json: include_str!("../data/bure.json"),
    },
    EmbeddedEntry {
        id: "buse",
        game_code: "BUSE",
        json: include_str!("../data/buse.json"),
    },
    EmbeddedEntry {
        id: "butj",
        game_code: "BUTJ",
        json: include_str!("../data/butj.json"),
    },
    EmbeddedEntry {
        id: "buuj",
        game_code: "BUUJ",
        json: include_str!("../data/buuj.json"),
    },
    EmbeddedEntry {
        id: "buvj",
        game_code: "BUVJ",
        json: include_str!("../data/buvj.json"),
    },
    EmbeddedEntry {
        id: "buxd",
        game_code: "BUXD",
        json: include_str!("../data/buxd.json"),
    },
    EmbeddedEntry {
        id: "buye",
        game_code: "BUYE",
        json: include_str!("../data/buye.json"),
    },
    EmbeddedEntry {
        id: "buze",
        game_code: "BUZE",
        json: include_str!("../data/buze.json"),
    },
    EmbeddedEntry {
        id: "bvaj",
        game_code: "BVAJ",
        json: include_str!("../data/bvaj.json"),
    },
    EmbeddedEntry {
        id: "bvbj",
        game_code: "BVBJ",
        json: include_str!("../data/bvbj.json"),
    },
    EmbeddedEntry {
        id: "bvcj",
        game_code: "BVCJ",
        json: include_str!("../data/bvcj.json"),
    },
    EmbeddedEntry {
        id: "bvdj",
        game_code: "BVDJ",
        json: include_str!("../data/bvdj.json"),
    },
    EmbeddedEntry {
        id: "bvej",
        game_code: "BVEJ",
        json: include_str!("../data/bvej.json"),
    },
    EmbeddedEntry {
        id: "bvgj",
        game_code: "BVGJ",
        json: include_str!("../data/bvgj.json"),
    },
    EmbeddedEntry {
        id: "bvhj",
        game_code: "BVHJ",
        json: include_str!("../data/bvhj.json"),
    },
    EmbeddedEntry {
        id: "bw3p",
        game_code: "BW3P",
        json: include_str!("../data/bw3p.json"),
    },
    EmbeddedEntry {
        id: "bw4j",
        game_code: "BW4J",
        json: include_str!("../data/bw4j.json"),
    },
    EmbeddedEntry {
        id: "bw4p",
        game_code: "BW4P",
        json: include_str!("../data/bw4p.json"),
    },
    EmbeddedEntry {
        id: "bw5e",
        game_code: "BW5E",
        json: include_str!("../data/bw5e.json"),
    },
    EmbeddedEntry {
        id: "bw6p",
        game_code: "BW6P",
        json: include_str!("../data/bw6p.json"),
    },
    EmbeddedEntry {
        id: "bw7p",
        game_code: "BW7P",
        json: include_str!("../data/bw7p.json"),
    },
    EmbeddedEntry {
        id: "bw8p",
        game_code: "BW8P",
        json: include_str!("../data/bw8p.json"),
    },
    EmbeddedEntry {
        id: "bw9p",
        game_code: "BW9P",
        json: include_str!("../data/bw9p.json"),
    },
    EmbeddedEntry {
        id: "bwaj",
        game_code: "BWAJ",
        json: include_str!("../data/bwaj.json"),
    },
    EmbeddedEntry {
        id: "bwbp",
        game_code: "BWBP",
        json: include_str!("../data/bwbp.json"),
    },
    EmbeddedEntry {
        id: "bwdj",
        game_code: "BWDJ",
        json: include_str!("../data/bwdj.json"),
    },
    EmbeddedEntry {
        id: "bwee",
        game_code: "BWEE",
        json: include_str!("../data/bwee.json"),
    },
    EmbeddedEntry {
        id: "bwfj",
        game_code: "BWFJ",
        json: include_str!("../data/bwfj.json"),
    },
    EmbeddedEntry {
        id: "bwie",
        game_code: "BWIE",
        json: include_str!("../data/bwie.json"),
    },
    EmbeddedEntry {
        id: "bwkj",
        game_code: "BWKJ",
        json: include_str!("../data/bwkj.json"),
    },
    EmbeddedEntry {
        id: "bwle",
        game_code: "BWLE",
        json: include_str!("../data/bwle.json"),
    },
    EmbeddedEntry {
        id: "bwmj",
        game_code: "BWMJ",
        json: include_str!("../data/bwmj.json"),
    },
    EmbeddedEntry {
        id: "bwnj",
        game_code: "BWNJ",
        json: include_str!("../data/bwnj.json"),
    },
    EmbeddedEntry {
        id: "bwop",
        game_code: "BWOP",
        json: include_str!("../data/bwop.json"),
    },
    EmbeddedEntry {
        id: "bwpj",
        game_code: "BWPJ",
        json: include_str!("../data/bwpj.json"),
    },
    EmbeddedEntry {
        id: "bwse",
        game_code: "BWSE",
        json: include_str!("../data/bwse.json"),
    },
    EmbeddedEntry {
        id: "bwtp",
        game_code: "BWTP",
        json: include_str!("../data/bwtp.json"),
    },
    EmbeddedEntry {
        id: "bwve",
        game_code: "BWVE",
        json: include_str!("../data/bwve.json"),
    },
    EmbeddedEntry {
        id: "bwwe",
        game_code: "BWWE",
        json: include_str!("../data/bwwe.json"),
    },
    EmbeddedEntry {
        id: "bwxj",
        game_code: "BWXJ",
        json: include_str!("../data/bwxj.json"),
    },
    EmbeddedEntry {
        id: "bwyp",
        game_code: "BWYP",
        json: include_str!("../data/bwyp.json"),
    },
    EmbeddedEntry {
        id: "bwzp",
        game_code: "BWZP",
        json: include_str!("../data/bwzp.json"),
    },
    EmbeddedEntry {
        id: "bx2e",
        game_code: "BX2E",
        json: include_str!("../data/bx2e.json"),
    },
    EmbeddedEntry {
        id: "bx3e",
        game_code: "BX3E",
        json: include_str!("../data/bx3e.json"),
    },
    EmbeddedEntry {
        id: "bx3p",
        game_code: "BX3P",
        json: include_str!("../data/bx3p.json"),
    },
    EmbeddedEntry {
        id: "bx4e",
        game_code: "BX4E",
        json: include_str!("../data/bx4e.json"),
    },
    EmbeddedEntry {
        id: "bx5e",
        game_code: "BX5E",
        json: include_str!("../data/bx5e.json"),
    },
    EmbeddedEntry {
        id: "bxfe",
        game_code: "BXFE",
        json: include_str!("../data/bxfe.json"),
    },
    EmbeddedEntry {
        id: "bxfp",
        game_code: "BXFP",
        json: include_str!("../data/bxfp.json"),
    },
    EmbeddedEntry {
        id: "bxge",
        game_code: "BXGE",
        json: include_str!("../data/bxge.json"),
    },
    EmbeddedEntry {
        id: "bxhe",
        game_code: "BXHE",
        json: include_str!("../data/bxhe.json"),
    },
    EmbeddedEntry {
        id: "bxke",
        game_code: "BXKE",
        json: include_str!("../data/bxke.json"),
    },
    EmbeddedEntry {
        id: "bxse",
        game_code: "BXSE",
        json: include_str!("../data/bxse.json"),
    },
    EmbeddedEntry {
        id: "bxue",
        game_code: "BXUE",
        json: include_str!("../data/bxue.json"),
    },
    EmbeddedEntry {
        id: "bxux",
        game_code: "BXUX",
        json: include_str!("../data/bxux.json"),
    },
    EmbeddedEntry {
        id: "bxwd",
        game_code: "BXWD",
        json: include_str!("../data/bxwd.json"),
    },
    EmbeddedEntry {
        id: "by2e",
        game_code: "BY2E",
        json: include_str!("../data/by2e.json"),
    },
    EmbeddedEntry {
        id: "by3j",
        game_code: "BY3J",
        json: include_str!("../data/by3j.json"),
    },
    EmbeddedEntry {
        id: "by6e",
        game_code: "BY6E",
        json: include_str!("../data/by6e.json"),
    },
    EmbeddedEntry {
        id: "by6p",
        game_code: "BY6P",
        json: include_str!("../data/by6p.json"),
    },
    EmbeddedEntry {
        id: "by7e",
        game_code: "BY7E",
        json: include_str!("../data/by7e.json"),
    },
    EmbeddedEntry {
        id: "byde",
        game_code: "BYDE",
        json: include_str!("../data/byde.json"),
    },
    EmbeddedEntry {
        id: "bydp",
        game_code: "BYDP",
        json: include_str!("../data/bydp.json"),
    },
    EmbeddedEntry {
        id: "byfe",
        game_code: "BYFE",
        json: include_str!("../data/byfe.json"),
    },
    EmbeddedEntry {
        id: "byge",
        game_code: "BYGE",
        json: include_str!("../data/byge.json"),
    },
    EmbeddedEntry {
        id: "bygj",
        game_code: "BYGJ",
        json: include_str!("../data/bygj.json"),
    },
    EmbeddedEntry {
        id: "byhe",
        game_code: "BYHE",
        json: include_str!("../data/byhe.json"),
    },
    EmbeddedEntry {
        id: "byij",
        game_code: "BYIJ",
        json: include_str!("../data/byij.json"),
    },
    EmbeddedEntry {
        id: "bylp",
        game_code: "BYLP",
        json: include_str!("../data/bylp.json"),
    },
    EmbeddedEntry {
        id: "byop",
        game_code: "BYOP",
        json: include_str!("../data/byop.json"),
    },
    EmbeddedEntry {
        id: "bypp",
        game_code: "BYPP",
        json: include_str!("../data/bypp.json"),
    },
    EmbeddedEntry {
        id: "bysj",
        game_code: "BYSJ",
        json: include_str!("../data/bysj.json"),
    },
    EmbeddedEntry {
        id: "byue",
        game_code: "BYUE",
        json: include_str!("../data/byue.json"),
    },
    EmbeddedEntry {
        id: "byup",
        game_code: "BYUP",
        json: include_str!("../data/byup.json"),
    },
    EmbeddedEntry {
        id: "byve",
        game_code: "BYVE",
        json: include_str!("../data/byve.json"),
    },
    EmbeddedEntry {
        id: "bywe",
        game_code: "BYWE",
        json: include_str!("../data/bywe.json"),
    },
    EmbeddedEntry {
        id: "byxe",
        game_code: "BYXE",
        json: include_str!("../data/byxe.json"),
    },
    EmbeddedEntry {
        id: "byye",
        game_code: "BYYE",
        json: include_str!("../data/byye.json"),
    },
    EmbeddedEntry {
        id: "bz2j",
        game_code: "BZ2J",
        json: include_str!("../data/bz2j.json"),
    },
    EmbeddedEntry {
        id: "bz3e",
        game_code: "BZ3E",
        json: include_str!("../data/bz3e.json"),
    },
    EmbeddedEntry {
        id: "bz4e",
        game_code: "BZ4E",
        json: include_str!("../data/bz4e.json"),
    },
    EmbeddedEntry {
        id: "bz5e",
        game_code: "BZ5E",
        json: include_str!("../data/bz5e.json"),
    },
    EmbeddedEntry {
        id: "bz6e",
        game_code: "BZ6E",
        json: include_str!("../data/bz6e.json"),
    },
    EmbeddedEntry {
        id: "bzce",
        game_code: "BZCE",
        json: include_str!("../data/bzce.json"),
    },
    EmbeddedEntry {
        id: "bzdj",
        game_code: "BZDJ",
        json: include_str!("../data/bzdj.json"),
    },
    EmbeddedEntry {
        id: "bzfj",
        game_code: "BZFJ",
        json: include_str!("../data/bzfj.json"),
    },
    EmbeddedEntry {
        id: "bzgj",
        game_code: "BZGJ",
        json: include_str!("../data/bzgj.json"),
    },
    EmbeddedEntry {
        id: "bzlj",
        game_code: "BZLJ",
        json: include_str!("../data/bzlj.json"),
    },
    EmbeddedEntry {
        id: "bzme",
        game_code: "BZME",
        json: include_str!("../data/bzme.json"),
    },
    EmbeddedEntry {
        id: "bzoj",
        game_code: "BZOJ",
        json: include_str!("../data/bzoj.json"),
    },
    EmbeddedEntry {
        id: "bzpe",
        game_code: "BZPE",
        json: include_str!("../data/bzpe.json"),
    },
    EmbeddedEntry {
        id: "bzre",
        game_code: "BZRE",
        json: include_str!("../data/bzre.json"),
    },
    EmbeddedEntry {
        id: "bzse",
        game_code: "BZSE",
        json: include_str!("../data/bzse.json"),
    },
    EmbeddedEntry {
        id: "bzte",
        game_code: "BZTE",
        json: include_str!("../data/bzte.json"),
    },
    EmbeddedEntry {
        id: "bzue",
        game_code: "BZUE",
        json: include_str!("../data/bzue.json"),
    },
    EmbeddedEntry {
        id: "bzwj",
        game_code: "BZWJ",
        json: include_str!("../data/bzwj.json"),
    },
    EmbeddedEntry {
        id: "fade",
        game_code: "FADE",
        json: include_str!("../data/fade.json"),
    },
    EmbeddedEntry {
        id: "fbfj",
        game_code: "FBFJ",
        json: include_str!("../data/fbfj.json"),
    },
    EmbeddedEntry {
        id: "fbme",
        game_code: "FBME",
        json: include_str!("../data/fbme.json"),
    },
    EmbeddedEntry {
        id: "fclj",
        game_code: "FCLJ",
        json: include_str!("../data/fclj.json"),
    },
    EmbeddedEntry {
        id: "fddj",
        game_code: "FDDJ",
        json: include_str!("../data/fddj.json"),
    },
    EmbeddedEntry {
        id: "fdke",
        game_code: "FDKE",
        json: include_str!("../data/fdke.json"),
    },
    EmbeddedEntry {
        id: "fdme",
        game_code: "FDME",
        json: include_str!("../data/fdme.json"),
    },
    EmbeddedEntry {
        id: "febe",
        game_code: "FEBE",
        json: include_str!("../data/febe.json"),
    },
    EmbeddedEntry {
        id: "ffmj",
        game_code: "FFMJ",
        json: include_str!("../data/ffmj.json"),
    },
    EmbeddedEntry {
        id: "fggj",
        game_code: "FGGJ",
        json: include_str!("../data/fggj.json"),
    },
    EmbeddedEntry {
        id: "fgzj",
        game_code: "FGZJ",
        json: include_str!("../data/fgzj.json"),
    },
    EmbeddedEntry {
        id: "fice",
        game_code: "FICE",
        json: include_str!("../data/fice.json"),
    },
    EmbeddedEntry {
        id: "flbe",
        game_code: "FLBE",
        json: include_str!("../data/flbe.json"),
    },
    EmbeddedEntry {
        id: "fm2j",
        game_code: "FM2J",
        json: include_str!("../data/fm2j.json"),
    },
    EmbeddedEntry {
        id: "fmbj",
        game_code: "FMBJ",
        json: include_str!("../data/fmbj.json"),
    },
    EmbeddedEntry {
        id: "fmkj",
        game_code: "FMKJ",
        json: include_str!("../data/fmkj.json"),
    },
    EmbeddedEntry {
        id: "fmpj",
        game_code: "FMPJ",
        json: include_str!("../data/fmpj.json"),
    },
    EmbeddedEntry {
        id: "fmre",
        game_code: "FMRE",
        json: include_str!("../data/fmre.json"),
    },
    EmbeddedEntry {
        id: "fnmj",
        game_code: "FNMJ",
        json: include_str!("../data/fnmj.json"),
    },
    EmbeddedEntry {
        id: "fp7e",
        game_code: "FP7E",
        json: include_str!("../data/fp7e.json"),
    },
    EmbeddedEntry {
        id: "fpmj",
        game_code: "FPMJ",
        json: include_str!("../data/fpmj.json"),
    },
    EmbeddedEntry {
        id: "fptj",
        game_code: "FPTJ",
        json: include_str!("../data/fptj.json"),
    },
    EmbeddedEntry {
        id: "fsdj",
        game_code: "FSDJ",
        json: include_str!("../data/fsdj.json"),
    },
    EmbeddedEntry {
        id: "fsme",
        game_code: "FSME",
        json: include_str!("../data/fsme.json"),
    },
    EmbeddedEntry {
        id: "fsoj",
        game_code: "FSOJ",
        json: include_str!("../data/fsoj.json"),
    },
    EmbeddedEntry {
        id: "fsrj",
        game_code: "FSRJ",
        json: include_str!("../data/fsrj.json"),
    },
    EmbeddedEntry {
        id: "ftbj",
        game_code: "FTBJ",
        json: include_str!("../data/ftbj.json"),
    },
    EmbeddedEntry {
        id: "ftkj",
        game_code: "FTKJ",
        json: include_str!("../data/ftkj.json"),
    },
    EmbeddedEntry {
        id: "ftuj",
        game_code: "FTUJ",
        json: include_str!("../data/ftuj.json"),
    },
    EmbeddedEntry {
        id: "ftwj",
        game_code: "FTWJ",
        json: include_str!("../data/ftwj.json"),
    },
    EmbeddedEntry {
        id: "fwcj",
        game_code: "FWCJ",
        json: include_str!("../data/fwcj.json"),
    },
    EmbeddedEntry {
        id: "fxve",
        game_code: "FXVE",
        json: include_str!("../data/fxve.json"),
    },
    EmbeddedEntry {
        id: "fzle",
        game_code: "FZLE",
        json: include_str!("../data/fzle.json"),
    },
    EmbeddedEntry {
        id: "fzlj",
        game_code: "FZLJ",
        json: include_str!("../data/fzlj.json"),
    },
    EmbeddedEntry {
        id: "ghtj",
        game_code: "GHTJ",
        json: include_str!("../data/ghtj.json"),
    },
    EmbeddedEntry {
        id: "khpj",
        game_code: "KHPJ",
        json: include_str!("../data/khpj.json"),
    },
    EmbeddedEntry {
        id: "kyge",
        game_code: "KYGE",
        json: include_str!("../data/kyge.json"),
    },
    EmbeddedEntry {
        id: "mako",
        game_code: "MAKO",
        json: include_str!("../data/mako.json"),
    },
    EmbeddedEntry {
        id: "metj",
        game_code: "METJ",
        json: include_str!("../data/metj.json"),
    },
    EmbeddedEntry {
        id: "peaj",
        game_code: "PEAJ",
        json: include_str!("../data/peaj.json"),
    },
    EmbeddedEntry {
        id: "psae",
        game_code: "PSAE",
        json: include_str!("../data/psae.json"),
    },
    EmbeddedEntry {
        id: "rare",
        game_code: "RARE",
        json: include_str!("../data/rare.json"),
    },
    EmbeddedEntry {
        id: "rzwe",
        game_code: "RZWE",
        json: include_str!("../data/rzwe.json"),
    },
    EmbeddedEntry {
        id: "tchk",
        game_code: "TCHK",
        json: include_str!("../data/tchk.json"),
    },
    EmbeddedEntry {
        id: "u32e",
        game_code: "U32E",
        json: include_str!("../data/u32e.json"),
    },
    EmbeddedEntry {
        id: "u33j",
        game_code: "U33J",
        json: include_str!("../data/u33j.json"),
    },
    EmbeddedEntry {
        id: "u3ie",
        game_code: "U3IE",
        json: include_str!("../data/u3ie.json"),
    },
    EmbeddedEntry {
        id: "v49e",
        game_code: "V49E",
        json: include_str!("../data/v49e.json"),
    },
    EmbeddedEntry {
        id: "xxxx",
        game_code: "XXXX",
        json: include_str!("../data/xxxx.json"),
    },
    EmbeddedEntry {
        id: "zmde",
        game_code: "ZMDE",
        json: include_str!("../data/zmde.json"),
    },
];

/// Return the total count of embedded save format definitions.
pub const fn count() -> usize {
    REGISTRY.len()
}

/// Return all embedded save-definition IDs.
pub fn list_ids() -> Vec<&'static str> {
    REGISTRY.iter().map(|e| e.id).collect()
}

/// Return all embedded 4-character GBA game codes.
pub fn list_game_codes() -> Vec<&'static str> {
    REGISTRY.iter().map(|e| e.game_code).collect()
}

fn cached_definitions() -> Result<&'static [SaveDefinition]> {
    static CACHE: OnceLock<Vec<SaveDefinition>> = OnceLock::new();
    if let Some(defs) = CACHE.get() {
        return Ok(defs.as_slice());
    }
    let parsed: Vec<SaveDefinition> = REGISTRY
        .iter()
        .map(|e| SaveDefinition::from_json(e.json))
        .collect::<Result<Vec<_>>>()?;
    Ok(CACHE.get_or_init(|| parsed).as_slice())
}

/// Parse and return every embedded [`SaveDefinition`].
pub fn all() -> Result<Vec<SaveDefinition>> {
    Ok(cached_definitions()?.to_vec())
}

/// Look up an embedded [`SaveDefinition`] by `id` or 4-character `game_code`
/// (case-insensitive). If no exact match is found, falls back to a 3-character
/// family prefix match.
pub fn find(id_or_game_code: &str) -> Result<Option<SaveDefinition>> {
    let needle = id_or_game_code.trim();
    let defs = cached_definitions()?;
    for (i, entry) in REGISTRY.iter().enumerate() {
        if entry.id.eq_ignore_ascii_case(needle) || entry.game_code.eq_ignore_ascii_case(needle) {
            return Ok(defs.get(i).cloned());
        }
    }
    if needle.is_ascii() && needle.len() >= 3 {
        let prefix = &needle[..3];
        for (i, entry) in REGISTRY.iter().enumerate() {
            if entry
                .game_code
                .get(..3)
                .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
            {
                return Ok(defs.get(i).cloned());
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_save::{decode_save, fix_checksums, verify_save};

    #[test]
    fn all_embedded_definitions_parse_and_validate() {
        let defs = all().expect("all embedded JSON definitions must parse and validate");
        assert_eq!(defs.len(), count());
        assert_eq!(defs.len(), 1451);
    }

    #[test]
    fn lookup_by_game_code_and_id_case_insensitive() {
        let by_upper = find("AHRE").unwrap().expect("found AHRE");
        let by_lower = find("ahre").unwrap().expect("found ahre");
        assert_eq!(by_upper, by_lower);
        let by_family = find("AHR").unwrap().expect("found by family prefix AHR");
        assert_eq!(by_upper, by_family);
        assert!(find("ZZZZ").unwrap().is_none());
        // Non-ASCII UTF-8 input must never panic on byte-index slicing
        assert!(find("日本語").unwrap().is_none());
        assert!(find("éé").unwrap().is_none());
    }

    #[test]
    fn synthetic_round_trip_for_every_embedded_definition() {
        for def in all().unwrap() {
            let mut buf = vec![0x33u8; def.size_bytes];
            for sig in &def.magic_signatures {
                buf[sig.offset..sig.offset + sig.bytes.len()].copy_from_slice(&sig.bytes);
            }
            def.encode_from_logical(&mut buf);
            fix_checksums(&def, &mut buf)
                .unwrap_or_else(|e| panic!("fix_checksums failed for {}: {e}", def.id));
            let report = verify_save(&def, &buf)
                .unwrap_or_else(|e| panic!("verify_save failed for {}: {e}", def.id));
            assert!(
                report.valid,
                "synthetic save for {} failed verification: {:?}",
                def.id, report
            );
            let decoded = decode_save(&def, &buf)
                .unwrap_or_else(|e| panic!("decode_save failed for {}: {e}", def.id));
            assert_eq!(decoded.fields.len(), def.fields.len());
        }
    }
}
