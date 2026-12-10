## Project Pitch

I plan to build a task processing server. Clients will be able to submit jobs to the server, check the status of those jobs, and receive results once processing is complete.

The server will maintain a queue of pending jobs and process them using worker threads. As the project develops, I can use a linked data structure to implement the job queue, multithreading to allow multiple jobs to be processed concurrently, and a client-server architecture so remote clients can communicate with the server.

## Ownership Experiment

I used a `String` to represent a job ID and an `i32` to represent the maximum number of worker threads.

When the `String` is passed into a function by value, ownership moves into that function. The original variable can no longer be used afterward.

The `i32` behaves differently because it implements the `Copy` trait. Passing it into a function copies the value, so the original variable remains valid and can still be used.

## Client-Server

The server binds to `127.0.0.1:8080` with `TcpListener` and gives each client its own thread. Every thread shares the same job queue (`Arc<Mutex<LinkedList<Job>>>`). The client sends one command per line. The server applies the command to the queue and writes back one reply line with the `Write` trait. Every reply starts with `OK` or `ERROR`.

| Command | Action |
|---|---|
| `SUBMIT <id> <minutes> <description>` | Add a job to the end of the queue |
| `NEXT` | Take the oldest job off the queue to process it |
| `STATUS <id>` | Show where a job is in the queue |
| `LIST` | Show every waiting job |
| `COUNT` | Show how many jobs are waiting |
| `QUIT` | Close the connection |

Domain rules: a job id cannot already be in the queue, the time must be from 1 to 1440 minutes, and the description cannot be empty. `NEXT` on an empty queue is an error.

Run it in two terminals:

```
cargo run -- server
cargo run -- client
```

The client uses `TcpStream::connect()` and sends a fixed set of commands, including some that break the rules on purpose. `cargo test` also starts a server on a free port and checks the replies over a real TCP connection.
