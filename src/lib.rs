//! gitsession: several git accounts on one computer, signed in at the same time, each
//! terminal using the one picked for it.
//!
//! Nothing global is changed. A terminal that runs `gitsession use alice` gets environment
//! variables that only its own programs see:
//!
//! - `GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_n` and `GIT_CONFIG_VALUE_n` give git, in that terminal
//!   only, the account's `user.name` and `user.email`, and a credential helper for the
//!   account's host that answers with the account's token (`gitsession credential`);
//! - `GIT_SSH_COMMAND`, when the account has its own SSH key;
//! - `GITSESSION_ACCOUNT`, which account this is.
//!
//! Another terminal, with another account, has its own variables: both work at once.
//! Programs (like an IDE) can do the same for a single git command with [`session::process_env`].

pub mod account;
pub mod credential;
pub mod device;
pub mod keys;
pub mod remote;
pub mod session;
pub mod signin;
pub mod tokens;
pub mod verify;

pub use account::{Account, Store};
