fn main() {
    println!("cargo::rerun-if-changed=src/wrapper.cpp");
    println!("cargo::rerun-if-changed=signalsmith-stretch");
    println!("cargo::rerun-if-changed=signalsmith-linear");
    cc::Build::new()
        .file("src/wrapper.cpp")
        .include("signalsmith-stretch")
        .include(".")
        .cpp(true)
        .std("c++14")
        // Its tests of debug builds are no use to Nova, and its loops need the optimizer.
        .opt_level(3)
        .define("_USE_MATH_DEFINES", None)
        .warnings(false)
        .compile("signalsmith-stretch");
}
