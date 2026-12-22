# Cadlo for Visual Studio Code

This extension highlights Cadlo source in files ending in .cadlo. It recognizes declarations, types, control-flow blocks, operators, numbers, strings and comments.

**Cadlo: Show Diagram** draws the block diagram of a composite block, with the execution order the compiler derives, or the state diagram of a block with states, with transition priorities and `*` transitions. Selecting a block, port, state or transition jumps to its source. The diagram updates when the source changes. The text stays the only source.

Download the `cadlo-0.3.0.vsix` extension from the [Cadlo releases](https://github.com/cadlo-lang/cadlo/releases) and install it with **Extensions: Install from VSIX** in Visual Studio Code. The diagram command needs the `cadlo` executable on `PATH`, or set `cadlo.executablePath` in your user settings.

To build a VSIX, run the following from the extension directory with the VS Code Extension Manager CLI installed.

    vsce package --no-dependencies
    code --install-extension cadlo-0.3.0.vsix

Open a Cadlo example and check that the status bar shows Cadlo as the language mode. Run **Cadlo: Show Diagram** to open the view.
