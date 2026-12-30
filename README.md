# tapo-scenes

Save the current state of Tapo colour bulbs (L630 and similar) as a named scene, and apply it again later.
It talks to the bulbs over the local network using the [tapo](https://github.com/mihai-dinculescu/tapo) library.

## Build

    cargo build --release

The program is written to `target/release/tapo-scenes.exe`.

## Use

    tapo-scenes find                      find devices (no login needed)
    tapo-scenes list                      show each bulb's current settings
    tapo-scenes save <scene> [name ...]   save current settings as a scene
    tapo-scenes run <scene>               apply a saved scene
    tapo-scenes scenes                    list saved scenes
    tapo-scenes logout                    forget the saved login

## Saving

A scene holds on/off, brightness, and either colour or white temperature. It does not hold light effects;
`save` warns about a bulb that is running one. `save` writes nothing if a bulb reports a state that could not
be applied again, and names that bulb.

## Test

    cargo test

The tests need no bulbs, network or saved login.

## Notes

- Windows only as written: the TP-Link login is kept in Windows Credential Manager.
- Scenes are stored in a `scenes` folder next to the program, and are not committed.
  `cargo clean` removes scenes saved by a program run from `target`.
- Discovery broadcasts to `192.168.1.255`. Set `TAPO_DISCOVERY_TARGET` for another network.
- Scenes are separate from Shortcuts in the Tapo app.
