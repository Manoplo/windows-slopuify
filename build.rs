//! Pone en los `.exe` el icono y los datos que enseña el Explorador.

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=assets/slopuify.ico");
    winresource::WindowsResource::new()
        .set_icon("assets/slopuify.ico")
        // El nombre que sale en el dock y en el Administrador de tareas.
        .set("FileDescription", "Slopuify")
        .set("ProductName", "Slopuify")
        .compile()
}
