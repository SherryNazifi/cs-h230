use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::thread;

use crate::concurrent_users::SharedQueue;
use crate::job_lifetimes::Job;

// The address the server binds to and the client connects to
pub const SERVER_ADDRESS: &str = "127.0.0.1:8080";

// ----------------------------------------
// Protocol
// ----------------------------------------
//
// The client sends one command per line and the server answers with one line.
//
//   SUBMIT <id> <minutes> <description>   add a job to the end of the queue
//   NEXT                                  take the first job off the queue to work on it
//   STATUS <id>                           report where a job is in the queue
//   LIST                                  show every job in the queue
//   COUNT                                 show how many jobs are waiting
//   QUIT                                  close the connection
//
// Every answer starts with OK or ERROR so the client can tell them apart.

// Applies one command to the shared queue and returns the reply to send back
// The domain rules of the job server live here
pub fn handle_request(queue: &SharedQueue, request: &str) -> String {
    // Split off the command word, the rest of the line is its arguments
    let request = request.trim();
    let (command, arguments) = match request.split_once(' ') {
        Some((command, arguments)) => (command, arguments.trim()),
        None => (request, ""),
    };

    match command.to_uppercase().as_str() {
        "SUBMIT" => submit_job(queue, arguments),
        "NEXT" => next_job(queue),
        "STATUS" => job_status(queue, arguments),
        "LIST" => list_jobs(queue),
        "COUNT" => {
            let locked_queue = queue.lock().unwrap();
            format!("OK {} job(s) waiting", locked_queue.len())
        }
        "" => String::from("ERROR empty command"),
        other => format!("ERROR unknown command '{}'", other),
    }
}

// SUBMIT <id> <minutes> <description>
// Rules: the id must not already be in the queue,
// the time must be a whole number from 1 to 1440 minutes (one day),
// and the description must not be empty
fn submit_job(queue: &SharedQueue, arguments: &str) -> String {
    let mut parts = arguments.splitn(3, ' ');

    let id = parts.next().unwrap_or("").trim();
    let minutes = parts.next().unwrap_or("").trim();
    let description = parts.next().unwrap_or("").trim();

    if id.is_empty() || minutes.is_empty() || description.is_empty() {
        return String::from("ERROR usage: SUBMIT <id> <minutes> <description>");
    }

    let estimated_time: u32 = match minutes.parse() {
        Ok(value) if (1..=1440).contains(&value) => value,
        _ => return String::from("ERROR minutes must be a number from 1 to 1440"),
    };

    // Hold the lock for both the check and the add,
    // so two clients cannot submit the same id at the same time
    let mut locked_queue = queue.lock().unwrap();

    if find_position(&locked_queue, id).is_some() {
        return format!("ERROR job {} is already in the queue", id);
    }

    locked_queue.add(Job {
        id: id.to_string(),
        description: description.to_string(),
        estimated_time,
    });

    format!(
        "OK submitted {}, position {} in queue",
        id,
        locked_queue.len()
    )
}

// NEXT
// Removes the oldest job from the queue, the server now owns it as "in progress"
fn next_job(queue: &SharedQueue) -> String {
    let mut locked_queue = queue.lock().unwrap();

    match locked_queue.pop_front() {
        Some(job) => format!(
            "OK processing {} ({} minutes): {}",
            job.id, job.estimated_time, job.description
        ),
        None => String::from("ERROR queue is empty"),
    }
}

// STATUS <id>
fn job_status(queue: &SharedQueue, id: &str) -> String {
    if id.is_empty() {
        return String::from("ERROR usage: STATUS <id>");
    }

    let locked_queue = queue.lock().unwrap();

    match find_position(&locked_queue, id) {
        Some(index) => format!("OK {} is waiting at position {}", id, index + 1),
        None => format!("ERROR job {} is not in the queue", id),
    }
}

// LIST
fn list_jobs(queue: &SharedQueue) -> String {
    let locked_queue = queue.lock().unwrap();

    if locked_queue.len() == 0 {
        return String::from("OK queue is empty");
    }

    let mut entries = Vec::new();
    for index in 0..locked_queue.len() {
        if let Some(job) = locked_queue.get(index) {
            entries.push(format!("{}:{}({}m)", index + 1, job.id, job.estimated_time));
        }
    }

    format!("OK {}", entries.join(" "))
}

// Returns the index of the job with the given id, if it is in the queue
fn find_position(queue: &crate::job_queue::LinkedList<Job>, id: &str) -> Option<usize> {
    (0..queue.len()).find(|&index| queue.get(index).is_some_and(|job| job.id == id))
}

// ----------------------------------------
// Server
// ----------------------------------------

// Talks to one connected client until it sends QUIT or disconnects
pub fn handle_client(stream: TcpStream, queue: SharedQueue) -> std::io::Result<()> {
    let peer = stream.peer_addr()?;
    println!("[server] client {} connected", peer);

    // One handle for reading lines, the other for writing replies
    let reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;

    for line in reader.lines() {
        let request = line?;
        println!("[server] {} sent: {}", peer, request);

        if request.trim().eq_ignore_ascii_case("QUIT") {
            writer.write_all(b"OK goodbye\n")?;
            break;
        }

        let reply = handle_request(&queue, &request);

        // Write trait: send the reply back, ending it with a newline
        writer.write_all(reply.as_bytes())?;
        writer.write_all(b"\n")?;
        writer.flush()?;
    }

    println!("[server] client {} disconnected", peer);
    Ok(())
}

// Accepts connections forever, each client gets its own thread
// All threads share the same job queue
pub fn serve(listener: TcpListener, queue: SharedQueue) {
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let queue_for_client = Arc::clone(&queue);
                thread::spawn(move || {
                    if let Err(error) = handle_client(stream, queue_for_client) {
                        eprintln!("[server] connection error: {}", error);
                    }
                });
            }
            Err(error) => eprintln!("[server] failed to accept: {}", error),
        }
    }
}

// Binds to the address and starts serving
pub fn run_server(address: &str, queue: SharedQueue) -> std::io::Result<()> {
    let listener = TcpListener::bind(address)?;
    println!("[server] listening on {}", listener.local_addr()?);
    serve(listener, queue);
    Ok(())
}

// ----------------------------------------
// Client
// ----------------------------------------

// Connects to the server, sends every command, and returns the replies in order
pub fn send_commands<A: ToSocketAddrs>(address: A, commands: &[&str]) -> std::io::Result<Vec<String>> {
    let stream = TcpStream::connect(address)?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;

    let mut replies = Vec::new();

    for command in commands {
        writer.write_all(command.as_bytes())?;
        writer.write_all(b"\n")?;
        writer.flush()?;

        let mut reply = String::new();
        reader.read_line(&mut reply)?;
        replies.push(reply.trim_end().to_string());
    }

    Ok(replies)
}

// A demo client session that exercises every command and the domain rules
pub fn run_demo_client(address: &str) -> std::io::Result<()> {
    let commands = [
        "SUBMIT JOB-100 30 Process uploaded data",
        "SUBMIT JOB-101 20 Generate report",
        "SUBMIT JOB-100 5 Duplicate id",
        "SUBMIT JOB-102 0 Zero minutes",
        "COUNT",
        "LIST",
        "STATUS JOB-101",
        "NEXT",
        "STATUS JOB-100",
        "HELLO",
        "QUIT",
    ];

    println!("[client] connecting to {}", address);
    let replies = send_commands(address, &commands)?;

    for (command, reply) in commands.iter().zip(replies) {
        println!("[client] > {}", command);
        println!("[client] < {}", reply);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job_queue::LinkedList;
    use std::sync::Mutex;

    fn empty_queue() -> SharedQueue {
        Arc::new(Mutex::new(LinkedList::new()))
    }

    #[test]
    fn submit_then_next_follows_queue_order() {
        let queue = empty_queue();
        assert!(handle_request(&queue, "SUBMIT A 10 first").starts_with("OK"));
        assert!(handle_request(&queue, "SUBMIT B 10 second").starts_with("OK"));
        assert!(handle_request(&queue, "NEXT").contains("processing A"));
        assert_eq!(handle_request(&queue, "COUNT"), "OK 1 job(s) waiting");
    }

    #[test]
    fn rules_reject_bad_jobs() {
        let queue = empty_queue();
        handle_request(&queue, "SUBMIT A 10 first");
        assert!(handle_request(&queue, "SUBMIT A 10 again").starts_with("ERROR"));
        assert!(handle_request(&queue, "SUBMIT B 0 zero").starts_with("ERROR"));
        assert!(handle_request(&queue, "SUBMIT C abc words").starts_with("ERROR"));
        assert!(handle_request(&queue, "SUBMIT D 10").starts_with("ERROR"));
        assert!(handle_request(&queue, "NOPE").starts_with("ERROR"));
    }

    #[test]
    fn next_on_empty_queue_is_an_error() {
        let queue = empty_queue();
        assert_eq!(handle_request(&queue, "NEXT"), "ERROR queue is empty");
    }

    // Starts a real server on a free port and talks to it over TCP
    #[test]
    fn client_and_server_talk_over_tcp() {
        // Port 0 lets the operating system pick a free port
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let queue = empty_queue();

        let server_queue = Arc::clone(&queue);
        thread::spawn(move || serve(listener, server_queue));

        let replies = send_commands(
            address,
            &["SUBMIT JOB-1 15 Resize images", "STATUS JOB-1", "QUIT"],
        )
        .unwrap();

        assert_eq!(replies[0], "OK submitted JOB-1, position 1 in queue");
        assert_eq!(replies[1], "OK JOB-1 is waiting at position 1");
        assert_eq!(replies[2], "OK goodbye");

        // The server changed the shared queue
        assert_eq!(queue.lock().unwrap().len(), 1);
    }
}
