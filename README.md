# tapo-scenes

Save the current state of Tapo colour bulbs (L630 and similar) as a named scene, and apply it again later.
It talks to the bulbs over the local network using the [tapo](https://github.com/mihai-dinculescu/tapo) library.

## Build

    cargo build --release

The program is written to `target/release/tapo-scenes.exe`.

## Use

    tapo-scenes find                      find devices (no login needed)
    tapo-scenes list                      show each bulb's current settings
    tapo-scenes save <scene> [name ...] [--force]
                                          save current settings as a scene
    tapo-scenes run <scene>               apply a saved scene
    tapo-scenes scenes                    list saved scenes
    tapo-scenes logout                    forget the saved login
    tapo-scenes help                      show this text

`help`, `--help`, `-h` or no arguments print this and exit with code 0. An unknown command or wrong
arguments print it to standard error and exit with code 2. Apart from `--force` with `save`, and `--help`
or `-h` on its own, an argument starting with `-` is a wrong argument, so a scene or bulb name cannot start
with one. A command that fails exits with code 1.

## Login

The first command that needs the bulbs asks for your TP-Link account email and password. They are saved in
Windows Credential Manager once a bulb has been read with them; `tapo-scenes logout` removes them.

If `TAPO_USERNAME` and `TAPO_PASSWORD` are both set, they are used instead of the saved login, and are not
saved. The program says so when it does this. Setting only one of them is an error. An environment variable
is a much weaker place for a password than Credential Manager, because other programs can read it, so prefer
the saved login. `logout` does not affect these variables.

## Saving

A scene holds on/off, brightness, and either colour or white temperature. It does not hold light effects;
`save` warns about a bulb that is running one. `save` writes nothing if a bulb reports a state that could not
be applied again, and names that bulb.

So that a good scene is not replaced by a partial one, `save` also writes nothing if:

- a device could not be connected to or read,
- one of the names given matches no bulb, or
- the scene already exists and the new one would lack one of its bulbs, for example because a bulb
  did not answer the search. The missing bulbs are listed.

Add `--force` to save anyway, for instance after removing a bulb, or when some other device on the network
always fails. It still lists what it would otherwise have stopped for, including the bulbs the old scene
loses, unless that scene cannot be read. The new scene is written to a temporary file first, then renamed over
the old one.

## Test

    cargo test

The tests need no bulbs, network or saved login.

## Notes

- Windows only as written: the saved login is kept in Windows Credential Manager.
- Scenes are stored in a `scenes` folder next to the program, and are not committed.
  `cargo clean` removes scenes saved by a program run from `target`, and debug and release builds each
  see their own scenes. Put the program in a folder you can write to.
- Discovery broadcasts to `192.168.1.255`. Set `TAPO_DISCOVERY_TARGET` for another network.
- Scenes are separate from Shortcuts in the Tapo app.
