# Relay

https://github.com/user-attachments/assets/5e65c462-232b-4ec6-be9b-2b6af0abd80c

This is a small messaging app I built, that runs exclusively in a TUI in the terminal.

## Features
- Fully in the terminal
- Fast keyboard-based nav (mouse also supported)
- Activity Indiciators of whether people are currently online
- Unread message counters
- Searching everything from command palette

### Planned Features
- [ ] Code Syntax Highlighting
- [ ] directing input frmo other commands into messages with pipes
- [ ] Added git statuses directly to gcs
- [ ] Editing and deletng messages
- [ ] Emojis/icons

## Installation
You must first install rustup, instructions [here](https://rust-lang.org/tools/install/).

Then install relay by running `cargo install relay-chat`.

## Usage
Run `relay` to activate the tui and enter the chat. You create an account by choosing a username (your public identifier on the platform) and password. If you have made an account before log back in with the same username and password.

Once logged in, you can launch the command palette which is the primary way of doing things within relay, by pressing `Ctrl + K`. In order to send messages to another user, you must first add them as a contact. Search/navigate to `Add a contact` then select with `Enter`. Use tab to switch between fields, and first type a name for the contact and then search for their username and press enter to create.

Next go back to the command palette and select `New DM`, selecting your new contact, and then press enter. Now you can message them! You can create groups with mlutiple people in a similar way once you have added multiple contacts. Messages will automatically appear for the other user along with your username. They can add you as a contact.

https://github.com/user-attachments/assets/31dd7e0c-6a70-4547-a9b7-bb640dd8efad

