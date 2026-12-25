//! `nightsky-keys`: the one part of Project Night Sky that runs as administrator.
//! `nightsky keys install` sets it up; see [`nightsky_win::admin_keys`].

#![windows_subsystem = "windows"]

fn main() {
    nightsky_win::admin_keys::run();
}
