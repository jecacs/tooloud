fn main() {
    librecompose_desktop::app()
        .run(librecompose_desktop::context())
        .expect("the window could not start");
}
