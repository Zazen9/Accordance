//! A text WebSocket reduced to two channels, so the client logic is the same on desktop
//! (tokio-tungstenite) and in the browser (web-sys).

use futures::channel::mpsc;

#[derive(Debug)]
pub(crate) enum Incoming {
    Text(String),
    Closed { code: u16, reason: String },
}

pub(crate) struct Socket {
    pub outgoing: mpsc::UnboundedSender<String>,
    pub incoming: mpsc::UnboundedReceiver<Incoming>,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use native::{interval_ticks, open, spawn};

#[cfg(target_arch = "wasm32")]
pub(crate) use web::{interval_ticks, open, spawn};

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::{Incoming, Socket};
    use futures::{SinkExt, Stream, StreamExt, channel::mpsc};
    use std::{future::Future, time::Duration};
    use tokio_tungstenite::tungstenite::Message;

    pub(crate) fn spawn(future: impl Future<Output = ()> + Send + 'static) {
        tokio::spawn(future);
    }

    pub(crate) fn interval_ticks(every: Duration) -> impl Stream<Item = ()> + Send {
        let mut interval = tokio::time::interval(every);

        // the first tick fires at once, the keep-alive only wants the later ones
        interval.reset();

        futures::stream::unfold(interval, |mut interval| async move {
            interval.tick().await;
            Some(((), interval))
        })
    }

    pub(crate) async fn open(url: &str) -> Result<Socket, String> {
        let (stream, _) = tokio_tungstenite::connect_async(url)
            .await
            .map_err(|error| error.to_string())?;
        let (mut write, mut read) = stream.split();
        let (outgoing, mut outgoing_rx) = mpsc::unbounded::<String>();
        let (incoming_tx, incoming) = mpsc::unbounded();

        spawn(async move {
            while let Some(text) = outgoing_rx.next().await {
                if write.send(Message::text(text)).await.is_err() {
                    break;
                }
            }

            let _ = write.close().await;
        });

        spawn(async move {
            let mut closed = Incoming::Closed {
                code: 1006,
                reason: String::new(),
            };

            while let Some(message) = read.next().await {
                match message {
                    Ok(Message::Text(text)) => {
                        let _ = incoming_tx.unbounded_send(Incoming::Text(text.to_string()));
                    }
                    Ok(Message::Close(frame)) => {
                        if let Some(frame) = frame {
                            closed = Incoming::Closed {
                                code: frame.code.into(),
                                reason: frame.reason.to_string(),
                            };
                        }
                        break;
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }

            let _ = incoming_tx.unbounded_send(closed);
        });

        Ok(Socket { outgoing, incoming })
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use super::{Incoming, Socket};
    use futures::{Stream, StreamExt, channel::mpsc, channel::oneshot};
    use std::{future::Future, time::Duration};
    use wasm_bindgen::{JsCast, closure::Closure};
    use web_sys::{CloseEvent, Event, MessageEvent, WebSocket};

    pub(crate) fn spawn(future: impl Future<Output = ()> + 'static) {
        wasm_bindgen_futures::spawn_local(future);
    }

    pub(crate) fn interval_ticks(every: Duration) -> impl Stream<Item = ()> {
        gloo_timers::future::IntervalStream::new(every.as_millis() as u32)
    }

    pub(crate) async fn open(url: &str) -> Result<Socket, String> {
        let socket = WebSocket::new(url).map_err(|error| format!("{error:?}"))?;
        let (incoming_tx, incoming) = mpsc::unbounded();
        let (opened_tx, opened_rx) = oneshot::channel::<Result<(), String>>();
        let opened_tx = std::rc::Rc::new(std::cell::RefCell::new(Some(opened_tx)));

        let on_message = {
            let incoming_tx = incoming_tx.clone();

            Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
                if let Some(text) = event.data().as_string() {
                    let _ = incoming_tx.unbounded_send(Incoming::Text(text));
                }
            })
        };

        let on_open = {
            let opened_tx = opened_tx.clone();

            Closure::<dyn FnMut(Event)>::new(move |_| {
                if let Some(sender) = opened_tx.borrow_mut().take() {
                    let _ = sender.send(Ok(()));
                }
            })
        };

        let on_close = {
            let opened_tx = opened_tx.clone();

            Closure::<dyn FnMut(CloseEvent)>::new(move |event: CloseEvent| {
                if let Some(sender) = opened_tx.borrow_mut().take() {
                    let _ = sender.send(Err(format!("closed before opening ({})", event.code())));
                }

                let _ = incoming_tx.unbounded_send(Incoming::Closed {
                    code: event.code(),
                    reason: event.reason(),
                });
            })
        };

        socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        socket.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));

        // the socket owns these for its whole life, and one client lives as long as the page
        on_message.forget();
        on_open.forget();
        on_close.forget();

        opened_rx
            .await
            .map_err(|_| "socket dropped".to_string())??;

        let (outgoing, mut outgoing_rx) = mpsc::unbounded::<String>();

        spawn(async move {
            while let Some(text) = outgoing_rx.next().await {
                if socket.send_with_str(&text).is_err() {
                    break;
                }
            }

            let _ = socket.close();
        });

        Ok(Socket { outgoing, incoming })
    }
}
