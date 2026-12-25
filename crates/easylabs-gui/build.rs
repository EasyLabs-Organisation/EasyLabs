//! How the program of the window is linked.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // Before they start a program, file managers on Linux look at its head. One that can lie
    // anywhere in memory has the head of a library, and with some of them a double click on it
    // does nothing. So this program lies at a fixed place; the libraries, the stack and the heap
    // still lie elsewhere at every start.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo::rustc-link-arg-bins=-no-pie");
    }
}
