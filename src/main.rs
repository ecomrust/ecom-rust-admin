fn main() {
    #[cfg(target_arch = "wasm32")]
    ecom_rust_admin::mount();
    // The host build hands the shared stylesheet to build.sh.
    #[cfg(not(target_arch = "wasm32"))]
    print!("{}", ecom_ui::STYLES);
}
