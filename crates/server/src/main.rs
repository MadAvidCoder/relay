mod connection_manager;
mod db;

use connection_manager::ConnectionManager;
use relay_common::{
    AuthError, ClientProtocol, Connection, ConversationType, ErrorCodes, ServerProtocol,
};
use sqlx::postgres::PgPool;
use std::sync::Arc;
use tokio::sync::RwLock;
use uuid::Uuid;

use axum::{
    Router,
    extract::{
        State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    response::Response,
    routing::get,
};
use tokio::net::TcpListener;

async fn handle_socket(mut socket: WebSocket, state: AppState) {
    let (conns_tx, mut conns_rx) = tokio::sync::mpsc::channel::<ServerProtocol>(16);
    let mut user_id: Option<uuid::Uuid> = None;
    let mut conn_id: Option<uuid::Uuid> = None;

    let mut heartbeat = tokio::time::interval(std::time::Duration::from_secs(30));
    let mut last_pong = tokio::time::Instant::now();

    loop {
        tokio::select! {
            msg = conns_rx.recv() => {
                match msg {
                    Some(msg) => {
                        if let Err(e) = if let Ok(msg) = msg.to_json() {
                            socket.send(Message::Text(msg.into())).await
                        } else {
                            socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::InternalError, timestamp: chrono::Utc::now() }.to_json().unwrap_or("".into()).into())).await
                        }
                        {
                            eprintln!("Error sending message to client: {:?}", e);
                            break;
                        }
                    },
                    None => {
                        eprintln!("Connection manager channel closed.");
                        break;
                    }
                }
            }
            msg = socket.recv() => {
                match msg {
                    Some(Ok(msg)) => match msg {
                        Message::Text(text) => {
                            match ClientProtocol::from_json(&text) {
                                Ok(client_msg) => {
                                    match client_msg {
                                        ClientProtocol::Auth { username, password } => {
                                            if let Some(user_id) = user_id {
                                                eprintln!("User is already authenticated. Ignoring auth request.");
                                                socket.send(Message::Text(ServerProtocol::AuthFailure { user_id, reason: AuthError::AlreadyAuthenticated, timestamp: chrono::Utc::now() }.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                    eprintln!("Error sending auth failure message to client: {:?}", e);
                                                });
                                                continue;
                                            }
                                            let (auth, user) = match db::users::auth_user(&state.db, username.clone(), &password).await {
                                                Ok(u) => u,
                                                Err(e) => {
                                                    eprintln!("Error querying user from database: {:?}", e);
                                                    socket.send(Message::Text(ServerProtocol::AuthFailure { user_id: uuid::Uuid::nil(), reason: AuthError::UnknownError, timestamp: chrono::Utc::now() }.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                        eprintln!("Error sending auth failure message to client: {:?}", e);
                                                    });
                                                    continue;
                                                }
                                            };
                                            if auth {
                                                let u = if let Some(user_s) = user {
                                                    user_s
                                                } else {
                                                    match db::users::create_user(&state.db, username.clone(), username.clone(), &password).await {
                                                        Ok(user_so) => user_so,
                                                        Err(e) => {
                                                            eprintln!("Error creating user in database: {:?}", e);
                                                            socket.send(Message::Text(ServerProtocol::AuthFailure { user_id: uuid::Uuid::nil(), reason: AuthError::UnknownError, timestamp: chrono::Utc::now() }.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                                eprintln!("Error sending auth failure message to client: {:?}", e);
                                                            });
                                                            continue;
                                                        }
                                                    }
                                                };

                                                let connection = Connection::new(u.id);
                                                conn_id = Some(connection.id);
                                                let active_connection = connection_manager::ActiveConnection {
                                                    connection: connection.clone(),
                                                    sender: conns_tx.clone(),
                                                };
                                                let mut conns_perms = state.conns.write().await;
                                                let res = conns_perms.register(u.id, active_connection);
                                                drop(conns_perms);
                                                match res {
                                                    Ok(_) => {
                                                        user_id = Some(u.id);
                                                        socket.send(Message::Text(ServerProtocol::AuthSuccess { user: u, timestamp: chrono::Utc::now() }.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                            eprintln!("Error sending auth success message to client: {:?}", e);
                                                        });

                                                        let state_read = state.conns.read().await;
                                                        for conn in state_read.get_all() {
                                                            if let Err(e) = conn
                                                                .1
                                                                .sender
                                                                .send(ServerProtocol::ActivityUpdate {
                                                                    user_id: user_id.unwrap(),
                                                                    status: relay_common::ConnectionStatus::Online,
                                                                })
                                                                .await
                                                            {
                                                                eprintln!("Error sending message to recipient: {:?}", e);
                                                            }
                                                        }
                                                    }
                                                    Err(e) => {
                                                        eprintln!("Error registering connection: {:?}", e);
                                                        socket.send(Message::Text(ServerProtocol::AuthFailure { user_id: u.id, reason: AuthError::AlreadyConnected, timestamp: chrono::Utc::now() }.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                            eprintln!("Error sending auth failure message to client: {:?}", e);
                                                        });
                                                    }
                                                }
                                            } else {
                                                socket.send(Message::Text(ServerProtocol::AuthFailure { user_id: Uuid::nil(), reason: AuthError::InvalidCredentials, timestamp: chrono::Utc::now() }.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                    eprintln!("Error sending auth failure message to client: {:?}", e);
                                                });
                                            }
                                        }
                                        ClientProtocol::CreateConversation { users, name, mode } => {
                                            if user_id.is_none() {
                                                eprintln!("User is not authenticated. Cannot send message.");
                                                socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::NotAuthenticated, timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                    eprintln!("Error sending unauthenticated errror msg to client: {:?}", e);
                                                });
                                                continue;
                                            }
                                            if !users.iter().any(|&uid| uid == user_id.unwrap()) {
                                                eprintln!("Authenticated user must be part of the conversation.");
                                                socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::InvalidRequest, timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                    eprintln!("Error sending invalid request error to client: {:?}", e);
                                                });
                                                continue;
                                            }
                                            if mode == ConversationType::DM && users.len() != 2 {
                                                eprintln!("DMs are strictly One-One messaging.");
                                                socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::InvalidRequest, timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                    eprintln!("Error sending invalid request error to client: {:?}", e);
                                                });
                                                continue;
                                            }
                                            if mode == ConversationType::DM && let Ok(Some(id)) = db::conversations::find_dm(&state.db, (users[0], users[1])).await {
                                                eprintln!("DM already exists.");
                                                socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::DMExists(id), timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                    eprintln!("Error sending invalid request error to client: {:?}", e);
                                                });
                                                continue;
                                            }

                                            match db::conversations::create_conversation(&state.db, users, name, mode).await {
                                                Ok(conv) => {
                                                    println!("Conversation created: {:?}", conv);
                                                    socket.send(Message::Text(ServerProtocol::ConversationCreated { conversation: conv, timestamp: chrono::Utc::now() }.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                        eprintln!("Error sending conversation created message to client: {:?}", e);
                                                    });
                                                }
                                                Err(e) => {
                                                    eprintln!("Error creating conversation in database: {:?}", e);
                                                    socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::InternalError, timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                        eprintln!("Error sending internal error to client: {:?}", e);
                                                    });
                                                }
                                            }

                                        }
                                        ClientProtocol::SendMessage { message, conversation_id } => {
                                            if user_id.is_none() {
                                                eprintln!("User is not authenticated. Cannot send message.");
                                                socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::NotAuthenticated, timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                    eprintln!("Error sending unauthenticated errror msg to client: {:?}", e);
                                                });
                                                continue;
                                            }
                                            let sender_id = user_id.unwrap();

                                            let conversation = match db::conversations::get_conversation(&state.db, conversation_id, user_id.unwrap()).await {
                                                Ok(c) => {
                                                    if c.users.is_empty() {
                                                        eprintln!("Conversation not found. Cannot send message.");
                                                        socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::ConversationNotFound, timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                            eprintln!("Error sending conversation not found error to client: {:?}", e);
                                                        });
                                                        continue;
                                                    }
                                                    if !c.users.iter().any(|user| user.id == sender_id) {
                                                        eprintln!("Sender is not a member of the conversation. Cannot send message.");
                                                        socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::Unauthorised, timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                            eprintln!("Error sending unauthorized error to client: {:?}", e);
                                                        });
                                                        continue;
                                                    }
                                                    c
                                                },
                                                Err(e) => {
                                                    eprintln!("Error querying conversation from database: {:?}", e);
                                                    socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::InternalError, timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                        eprintln!("Error sending internal error to client: {:?}", e);
                                                    });
                                                    continue;
                                                }
                                            };

                                            let msg = match db::messages::create_message(&state.db, sender_id, conversation_id, message).await {
                                                Ok(msg) => msg,
                                                Err(e) => {
                                                    eprintln!("Error saving message to database: {:?}", e);
                                                    socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::InternalError, timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                        eprintln!("Error sending internal error to client: {:?}", e);
                                                    });
                                                    continue;
                                                }
                                            };

                                            for user in &conversation.users {
                                                let recipient_id = user.id;

                                                let state_read = state.conns.read().await;
                                                let sender = state_read.get(recipient_id).map(|recipient_conn| recipient_conn.sender.clone());
                                                drop(state_read);
                                                if let Some(sender) = sender
                                                    && let Err(e) = sender.send(ServerProtocol::NewMessage { message_id: msg.id, sender_id: msg.sender_id, conversation: conversation.clone(), message: msg.content.clone(), timestamp: msg.created_at }).await
                                                    {
                                                        eprintln!("Error sending message to recipient: {:?}", e);
                                                    }
                                            }
                                        },
                                        ClientProtocol::GetConversations => {
                                            if user_id.is_none() {
                                                eprintln!("User is not authenticated. Cannot get conversations.");
                                                socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::NotAuthenticated, timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                    eprintln!("Error sending unauthenticated errror msg to client: {:?}", e);
                                                });
                                                continue;
                                            }
                                            match db::conversations::get_user_conversations(&state.db, user_id.unwrap()).await {
                                                Ok(conversations) => {
                                                    socket.send(Message::Text(ServerProtocol::ConversationList { conversations, timestamp: chrono::Utc::now() }.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                        eprintln!("Error sending conversation created message to client: {:?}", e);
                                                    });
                                                }
                                                Err(e) => {
                                                    eprintln!("Error getting conversations from database: {:?}", e);
                                                    socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::InternalError, timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                        eprintln!("Error sending internal error to client: {:?}", e);
                                                    });
                                                }
                                            }
                                            let perms = state.conns.read().await;
                                            socket.send(Message::Text(ServerProtocol::ActivitySummary { active_users: perms.online()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                eprintln!("Error sending activity summary message to client: {:?}", e);
                                            });
                                        },
                                        ClientProtocol::GetUsers => {
                                            if user_id.is_none() {
                                                eprintln!("User is not authenticated. Cannot get users.");
                                                socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::NotAuthenticated, timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                    eprintln!("Error sending unauthenticated errror msg to client: {:?}", e);
                                                });
                                                continue;
                                            }
                                            match db::users::get_users(&state.db).await {
                                                Ok(users) => {
                                                    socket.send(Message::Text(ServerProtocol::AllUsers { users, timestamp: chrono::Utc::now() }.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                        eprintln!("Error sending users to client: {:?}", e);
                                                    });
                                                }
                                                Err(e) => {
                                                    eprintln!("Error getting conversations from database: {:?}", e);
                                                    socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::InternalError, timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                        eprintln!("Error sending internal error to client: {:?}", e);
                                                    });
                                                }
                                            }
                                        }
                                        ClientProtocol::GetMessages { conversation_id, limit, after } => {
                                            if user_id.is_none() {
                                             eprintln!("User is not authenticated. Cannot get conversations.");
                                                socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::NotAuthenticated, timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                    eprintln!("Error sending unauthenticated errror msg to client: {:?}", e);
                                                });
                                                continue;
                                            }
                                            match db::messages::get_messages_by_conversation_id(&state.db, conversation_id, limit, after, user_id.unwrap()).await {
                                                Ok(m) => {
                                                    socket.send(Message::Text(ServerProtocol::MessageHistory { conversation_id, messages: m, timestamp: chrono::Utc::now() }.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                                                                                eprintln!("Error sending conversation history to client: {:?}", e);
                                                    })
                                                },
                                                Err(e) => {
                                                    eprintln!("Error getting conversations from database: {:?}", e);
                                                    socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::InternalError, timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                                        eprintln!("Error sending internal error to client: {:?}", e);
                                                    });
                                                }
                                            }
                                        },
                                    }
                                }
                                Err(e) => {
                                    eprintln!("Error parsing client message: {:?}", e);
                                    socket.send(Message::Text(ServerProtocol::Error {code: ErrorCodes::InvalidRequest, timestamp: chrono::Utc::now()}.to_json().unwrap_or("".into()).into())).await.unwrap_or_else(|e| {
                                        eprintln!("Error sending invalid request error to client: {:?}", e);
                                    });
                                }
                            }
                        }
                        Message::Pong(_) => {
                            last_pong = tokio::time::Instant::now();
                        }
                        Message::Close(frame) => {
                            println!("Client disconnected: {:?}", frame);
                            break;
                        }
                        _ => {}
                    }
                    _ => {
                        println!("Client disconnected or error occurred.");
                        break;
                    }
                }
            }
            _ = heartbeat.tick() => {
                if last_pong.elapsed() > std::time::Duration::from_secs(60) {
                    eprintln!("Connection to client {:?} timed out.", user_id);
                    break;
                }

                if socket.send(Message::Ping(vec![].into())).await.is_err() {
                    eprintln!("Failed to send heartbeat.");
                    break;
                }
            }
        }
    }

    if let (Some(uid), Some(conn_id)) = (user_id, conn_id) {
        let mut state_write_perms = state.conns.write().await;
        state_write_perms.remove(uid, conn_id).unwrap_or_else(|e| {
            eprintln!("Error removing connection: {:?}", e);
        });
        drop(state_write_perms);

        let state_read = state.conns.read().await;
        for conn in state_read.get_all() {
            if let Err(e) = conn
                .1
                .sender
                .send(ServerProtocol::ActivityUpdate {
                    user_id: uid,
                    status: relay_common::ConnectionStatus::Offline,
                })
                .await
            {
                eprintln!("Error sending message to recipient: {:?}", e);
            }
        }
    }
}

async fn handler(ws: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    ws.on_upgrade(move |ws| handle_socket(ws, state))
}

#[derive(Debug, Clone)]
struct AppState {
    conns: Arc<RwLock<ConnectionManager>>,
    db: PgPool,
}

#[tokio::main]
async fn main() {
    if let Err(e) = dotenvy::dotenv() {
        panic!("Failed to load .env file: {:?}", e);
    }

    let db_url = std::env::var("DATABASE_URL").expect("DATABASE_URL must be set in .env file");
    let pool = db::get_pool(db_url)
        .await
        .expect("fatal: Failed to create database pool");
    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .expect("fatal: Failed to run database migrations");

    let app: Router = Router::new()
        .route("/ws", get(handler))
        .with_state(AppState {
            conns: Arc::new(RwLock::new(ConnectionManager::new())),
            db: pool,
        });
    let listener = TcpListener::bind("0.0.0.0:3000").await.unwrap();
    println!("Listening on port 3000");

    axum::serve(listener, app).await.unwrap();
}
