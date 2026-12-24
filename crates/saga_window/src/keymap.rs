use wayland_client::protocol::wl_keyboard::{self, KeymapFormat, WlKeyboard};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::{Connection, Dispatch, DispatchError, Proxy, QueueHandle, WEnum};

#[derive(Default)]
struct Waiting {
  seat: Option<WlSeat>,
  keyboard: Option<WlKeyboard>,
  arrived: bool,
}

impl Dispatch<WlRegistry, ()> for Waiting {
  fn event(waiting: &mut Self, registry: &WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, queue: &QueueHandle<Self>) {
    if let wl_registry::Event::Global { name, interface, version } = event
      && interface == "wl_seat"
    {
      waiting.seat = Some(registry.bind(name, version.min(3), queue, ()));
      waiting.keyboard = None;
      waiting.arrived = false;
    }
  }
}

impl Dispatch<WlSeat, ()> for Waiting {
  fn event(waiting: &mut Self, seat: &WlSeat, event: wl_seat::Event, _: &(), _: &Connection, queue: &QueueHandle<Self>) {
    if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(capabilities) } = event
      && waiting.seat.as_ref() == Some(seat)
    {
      if let Some(keyboard) = waiting.keyboard.take().filter(|keyboard| keyboard.version() >= 3) {
        keyboard.release();
      }
      waiting.keyboard = capabilities.contains(Capability::Keyboard).then(|| seat.get_keyboard(queue, ()));
    }
  }
}

impl Dispatch<WlKeyboard, ()> for Waiting {
  fn event(waiting: &mut Self, keyboard: &WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
    if let wl_keyboard::Event::Keymap {
      format: WEnum::Value(KeymapFormat::XkbV1), ..
    } = event
      && waiting.keyboard.as_ref() == Some(keyboard)
    {
      waiting.arrived = true;
    }
  }
}

pub(crate) fn wait_for_keymap(connection: &Connection) -> Result<(), DispatchError> {
  let mut events = connection.new_event_queue();
  connection.display().get_registry(&events.handle(), ());
  let mut waiting = Waiting::default();
  for _ in 0..3 {
    events.roundtrip(&mut waiting)?;
  }
  while waiting.keyboard.is_some() && !waiting.arrived {
    events.blocking_dispatch(&mut waiting)?;
    events.roundtrip(&mut waiting)?;
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::fs::File;
  use std::os::fd::AsFd;
  use std::os::unix::net::UnixStream;
  use std::sync::Arc;
  use std::sync::mpsc::{Receiver, TryRecvError, channel};
  use std::thread;
  use std::time::{Duration, Instant};
  use wayland_server::backend::ClientData;
  use wayland_server::protocol::wl_keyboard::{self, KeymapFormat, WlKeyboard};
  use wayland_server::protocol::wl_seat::{self, Capability, WlSeat};
  use wayland_server::{Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, New};

  struct Desktop {
    capabilities: Capability,
    format: Option<KeymapFormat>,
    seats: Vec<WlSeat>,
    keyboards: Vec<WlKeyboard>,
  }

  struct Connected;

  impl ClientData for Connected {}

  impl GlobalDispatch<WlSeat, ()> for Desktop {
    fn bind(desktop: &mut Self, _: &DisplayHandle, _: &Client, seat: New<WlSeat>, _: &(), init: &mut DataInit<'_, Self>) {
      let seat = init.init(seat, ());
      seat.capabilities(desktop.capabilities);
      desktop.seats.push(seat);
    }
  }

  impl Dispatch<WlSeat, ()> for Desktop {
    fn request(desktop: &mut Self, _: &Client, _: &WlSeat, request: wl_seat::Request, _: &(), _: &DisplayHandle, init: &mut DataInit<'_, Self>) {
      let wl_seat::Request::GetKeyboard { id } = request else { return };
      let keyboard = init.init(id, ());
      if let Some(format) = desktop.format {
        send_keymap(&keyboard, format);
      }
      desktop.keyboards.push(keyboard);
    }
  }

  impl Dispatch<WlKeyboard, ()> for Desktop {
    fn request(_: &mut Self, _: &Client, _: &WlKeyboard, _: wl_keyboard::Request, _: &(), _: &DisplayHandle, _: &mut DataInit<'_, Self>) {}
  }

  fn send_keymap(keyboard: &WlKeyboard, format: KeymapFormat) {
    let file = File::open("/dev/null").unwrap();
    keyboard.keymap(format, file.as_fd(), 0);
  }

  struct Opening {
    display: Display<Desktop>,
    desktop: Desktop,
    waited: Receiver<bool>,
  }

  impl Opening {
    fn new(capabilities: Capability, format: Option<KeymapFormat>) -> Self {
      let mut display = Display::<Desktop>::new().unwrap();
      display.handle().create_global::<Desktop, WlSeat, ()>(5, ());
      let (ours, theirs) = UnixStream::pair().unwrap();
      display.handle().insert_client(theirs, Arc::new(Connected)).unwrap();
      let (done, waited) = channel();
      thread::spawn(move || {
        let connection = Connection::from_socket(ours).unwrap();
        let _ = done.send(wait_for_keymap(&connection).is_ok());
      });
      let mut desktop = Desktop {
        capabilities,
        format,
        seats: Vec::new(),
        keyboards: Vec::new(),
      };
      display.dispatch_clients(&mut desktop).unwrap();
      Opening { display, desktop, waited }
    }

    fn turn(&mut self) {
      self.display.dispatch_clients(&mut self.desktop).unwrap();
      self.display.flush_clients().unwrap();
      thread::sleep(Duration::from_millis(1));
    }

    fn answer(&mut self, limit: Duration) -> Result<bool, TryRecvError> {
      let end = Instant::now() + limit;
      let mut answer = self.waited.try_recv();
      while answer == Err(TryRecvError::Empty) && Instant::now() < end {
        self.turn();
        answer = self.waited.try_recv();
      }
      answer
    }

    fn ends(&mut self) -> bool {
      self.answer(Duration::from_secs(10)) == Ok(true)
    }

    fn still_waits(&mut self) -> bool {
      self.answer(Duration::from_millis(200)) == Err(TryRecvError::Empty) && !self.desktop.keyboards.is_empty()
    }
  }

  #[test]
  fn waits_until_the_desktop_sends_a_keymap() {
    let mut opening = Opening::new(Capability::Keyboard, None);
    assert!(opening.still_waits());
    send_keymap(&opening.desktop.keyboards[0], KeymapFormat::XkbV1);
    assert!(opening.ends());
  }

  #[test]
  fn waits_past_a_keymap_the_window_cannot_read() {
    let mut opening = Opening::new(Capability::Keyboard, Some(KeymapFormat::NoKeymap));
    assert!(opening.still_waits());
    send_keymap(&opening.desktop.keyboards[0], KeymapFormat::XkbV1);
    assert!(opening.ends());
  }

  #[test]
  fn goes_on_when_the_keyboard_leaves() {
    let mut opening = Opening::new(Capability::Keyboard, None);
    assert!(opening.still_waits());
    opening.desktop.seats[0].capabilities(Capability::Pointer);
    assert!(opening.ends());
  }

  #[test]
  fn waits_for_the_newest_seat() {
    let mut opening = Opening::new(Capability::Keyboard, None);
    let second = opening.display.handle().create_global::<Desktop, WlSeat, ()>(5, ());
    assert!(opening.still_waits());
    assert_eq!(opening.desktop.seats.len(), 2);
    opening.display.handle().remove_global::<Desktop>(second);
    opening.desktop.seats[0].capabilities(Capability::Pointer);
    assert!(opening.still_waits());
    let asked = opening.desktop.keyboards.len();
    opening.desktop.seats[1].capabilities(Capability::Keyboard);
    assert!(opening.still_waits());
    assert_eq!(opening.desktop.keyboards.len(), asked + 1);
    send_keymap(opening.desktop.keyboards.last().unwrap(), KeymapFormat::XkbV1);
    assert!(opening.ends());
  }

  #[test]
  fn waits_for_a_seat_that_arrives_during_the_wait() {
    let mut opening = Opening::new(Capability::Keyboard, None);
    assert!(opening.still_waits());
    opening.display.handle().create_global::<Desktop, WlSeat, ()>(5, ());
    assert!(opening.still_waits());
    assert_eq!(opening.desktop.keyboards.len(), 2);
    send_keymap(&opening.desktop.keyboards[1], KeymapFormat::XkbV1);
    assert!(opening.ends());
  }

  #[test]
  fn goes_on_at_once_with_a_keymap() {
    let mut opening = Opening::new(Capability::Keyboard, Some(KeymapFormat::XkbV1));
    assert!(opening.ends());
    assert_eq!(opening.desktop.keyboards.len(), 1);
  }

  #[test]
  fn goes_on_at_once_without_a_keyboard() {
    let mut opening = Opening::new(Capability::Pointer, None);
    assert!(opening.ends());
    assert!(opening.desktop.keyboards.is_empty());
  }
}
