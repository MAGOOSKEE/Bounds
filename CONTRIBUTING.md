# Helping with Bounds

You do not have to write code to help.

- **Something is wrong?** [Tell us](https://github.com/MAGOOSKEE/Bounds/issues). Say which version you have (Settings,
  About), which Windows, and what you did just before. A screenshot helps.
- **An idea?** Open an issue as well. Say what you want to get done rather than only how, and look at
  [the plan](docs/ROADMAP.md) first.
- **A widget or a theme?** [This page](https://magooskee.github.io/Bounds/wiki/send.html) shows how to send one in for
  the store.

## Code

The [README](README.md) shows how to build Bounds. It needs a current Rust and the C++ build tools of Visual Studio.

- `src/main.rs` and `src/app/` are the program that stays running. It is plain Win32: no toolkit, no web view. Small and
  quick matters more than clever here.
- `src/bin/settings.rs` and `ui/` are the settings window, made with [Slint](https://slint.dev).
- `src/script.rs` and `vendor/lua/` run custom widgets.
- `site/` is the website, with the wiki and the store.

Before you send a pull request:

1. `cargo test --release --workspace` passes.
2. You have tried it on a real desktop, better still in a virtual machine: Bounds moves your icons about.
3. The code says what it does in plain words, and a changed feature is changed in the wiki too.
4. One thing at a time. A small change is looked at sooner than a large one. For something large, ask first.

## Release notes

Every release is told in [CHANGELOG.md](CHANGELOG.md), under its version number. The settings window, the release on GitHub
and the message after an update all use that text, so it is written for the people who use Bounds:

1. One plain sentence for each thing: what you can do now and where to find it, not how it was made.
2. The new things come first and are shown, each with a recording (`assets/demos/*.gif`) if it moves or a picture
   (`docs/images/`) if it does not. What was put right comes last, under Fixed, and needs none.
3. Record with `scripts/record_demos.py`: add a scene for each new thing, always in front of the same wallpaper, and look at
   every one before it goes in. If something that is seen in older recordings has changed, record those again.
4. A picture goes on the line below its item, as `<br><img src="..." width="520" alt="...">`. The words in `alt` say what
   happens in it.
5. The new recordings also go to the top of the What's new page (`demos_for` in `src/bin/settings.rs`, their words in
   `ui/settings.slint`), and to the page of the wiki that is about the same thing.

A test checks that the pictures are there, and that a release with new things (0.5.0, 0.6.0) shows some.

What you send in is published under the licence of Bounds, the [GNU General Public License 3.0](LICENSE).
