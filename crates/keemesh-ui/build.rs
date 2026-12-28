//! Compiles the Slint files and bundles the translations.

use slint_build::{CompilerConfiguration, DefaultTranslationContext};

fn main() {
    // The names of elements, which the tests look for. The program that ships
    // has none.
    let with_names = std::env::var("PROFILE").is_ok_and(|profile| profile == "debug")
        || std::env::var("SLINT_EMIT_DEBUG_INFO").is_ok_and(|value| value == "1");
    println!("cargo::rerun-if-env-changed=SLINT_EMIT_DEBUG_INFO");
    let configuration = CompilerConfiguration::new()
        // Fixed, because otherwise an environment variable or the desktop
        // decides which style is used.
        .with_style("fluent".into())
        .with_bundled_translations("../../i18n")
        .with_default_translation_context(DefaultTranslationContext::None)
        .with_debug_info(with_names);
    slint_build::compile_with_config("ui/main.slint", configuration)
        .expect("the Slint files are correct");
}
