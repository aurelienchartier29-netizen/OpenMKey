fn main() {
    // French is the source language of the .slint files; English comes from lang/en/*.po and is
    // bundled in the binary (selected at run time from the system language or the settings).
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles)
        .with_bundled_translations(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("lang"))
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", config).expect("Slint build failed");
    println!("cargo:rerun-if-changed=../../assets");
    println!("cargo:rerun-if-changed=lang");
}
