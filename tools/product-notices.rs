//! Select a product from the inventory written by tools/rust-notices.py.
//! Shared by the client build script and the server Docker build.
use std::{collections::BTreeSet, fmt::Write};

pub fn select(product: &str) -> String {
    let inventory = include_str!("../licenses/rust.txt").replace("\r\n", "\n");
    let (header, body) = inventory.split_once("\n\n").expect("inventory header");
    let mut sections = body.split("\n\n== [");
    let mut packages = sections.next().unwrap().lines();
    let mut selected = header.to_owned();
    selected.push('\n');
    let mut needed = BTreeSet::new();
    while let Some(package) = packages.next() {
        let url = packages.next().expect("package source link");
        let (_, terms) = package.split_once(" (").expect("product list");
        let (products, terms) = terms.split_once(") • ").expect("license expression");
        if products.split(", ").any(|p| p == product) {
            let (_, refs) = terms.rsplit_once('[').expect("notice numbers");
            needed.extend(refs.strip_suffix(']').unwrap().split(", "));
            write!(selected, "\n{package}\n{url}").unwrap();
        }
    }
    assert!(!needed.is_empty(), "no notices for {product}");
    for section in sections {
        let (id, _) = section.split_once("]\n\n").expect("numbered notice");
        if needed.remove(id) {
            write!(selected, "\n\n== [{section}").unwrap();
        }
    }
    assert!(
        needed.is_empty(),
        "missing notices for {product}: {needed:?}"
    );
    selected
}

// Used as a standalone program by docker/server.Dockerfile.
#[allow(dead_code)]
fn main() {
    print!("{}", select("server"));
}

#[test]
fn isolate_product_notices() {
    let markers = [
        ("web", "web-sys"),
        ("linux", "x11rb"),
        ("windows", "windows-sys"),
        ("server", "mediasoup-sys"),
    ];
    for (product, _) in markers {
        let output = select(product);
        for (other, package) in markers {
            let url = format!("https://crates.io/api/v1/crates/{package}/");
            assert_eq!(
                output.contains(&url),
                product == other,
                "{product} {package}"
            );
        }
    }
}
