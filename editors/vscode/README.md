# Cadlo for Visual Studio Code

This extension highlights Cadlo source in files ending in .cadlo. It recognizes declarations, types, control-flow blocks, operators, numbers, strings and comments.

To build a VSIX, run the following from the extension directory with the VS Code Extension Manager CLI installed.

    vsce package --no-dependencies
    code --install-extension cadlo-0.1.0.vsix

Open a Cadlo example and check that the status bar shows Cadlo as the language mode.
