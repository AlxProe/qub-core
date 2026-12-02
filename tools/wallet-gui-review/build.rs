use std::{env, fs, path::PathBuf};
fn item(source: &str, declaration: &str) -> String {
    let start = source.find(&format!("\n{declaration}")).expect(declaration)+1;
    let body=&source[start..];
    let end=body.find("\n}\n").expect("closing item brace")+3;
    body[..end].to_owned()
}
fn main() {
    let root=PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let out=PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let gui=root.join("src/bin/qub_core.rs");
    let panel=root.join("src/bin/core_wallet_security/mod.rs");
    println!("cargo:rerun-if-changed={}",gui.display());
    println!("cargo:rerun-if-changed={}",panel.display());
    let source=fs::read_to_string(gui).unwrap().replace("\r\n","\n");
    let mut generated=String::new();
    for name in ["EthereumWalletEntry","EthereumWalletBook"] {
        generated.push_str("#[derive(Clone, serde::Serialize, serde::Deserialize)]\n");
        if name=="EthereumWalletBook" { generated.push_str("#[serde(deny_unknown_fields)]\n"); }
        generated.push_str(&item(&source,&format!("struct {name} {{")));
        generated.push('\n');
    }
    // The production book requires Debug for its existing unit tests.
    generated.push_str("impl std::fmt::Debug for EthereumWalletBook { fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {f.debug_struct(\"EthereumWalletBook\").field(\"count\",&self.wallets.len()).finish()} }\n");
    generated.push_str(&item(&source,"impl Default for EthereumWalletBook {"));
    for name in ["now_unix_secs","keccak256","ethereum_address_from_secret","ethereum_checksum_address","generate_ethereum_wallet_entry"] {
        // now_unix_secs is a one-line function in the production source.
        if name=="now_unix_secs" {
            generated.push_str(source.lines().find(|l|l.starts_with("fn now_unix_secs(")).unwrap());
        } else { generated.push_str(&item(&source,&format!("fn {name}("))); }
        generated.push('\n');
    }
    fs::write(out.join("models.rs"),generated).unwrap();
    fs::copy(panel,out.join("security_panel.rs")).unwrap();
}
