//! The icon and the name that Windows shows for the program.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=../../packaging/icons/nova.ico");
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../../packaging/icons/nova.ico").set("ProductName", "Nova").set("FileDescription", "Nova");
        if let Err(e) = resource.compile() {
            println!("cargo:warning=no icon in the program: {e}");
        }
    }
}
