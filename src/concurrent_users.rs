use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::job_lifetimes::Job;
use crate::job_queue::LinkedList;

// The shared resource is the job queue of the server
// Arc lets every user thread own a handle to the same queue
// Mutex makes sure only one thread can change the queue at a time
pub type SharedQueue = Arc<Mutex<LinkedList<Job>>>;

// Makes a small "random" delay between 50 and 249 milliseconds
// The standard library has no random numbers, so we use the clock
// The user number is mixed in so the threads get different delays
fn random_delay(user_number: u32) -> Duration {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();

    let millis = 50 + ((nanos + user_number * 7919) % 200) as u64;

    Duration::from_millis(millis)
}

// Simulates several users submitting jobs to the server at the same time
pub fn simulate_users(queue: &SharedQueue, user_count: u32) {
    // We keep the handles so we can wait for every thread later
    let mut handles = Vec::new();

    for user_number in 1..=user_count {
        // Cloning the Arc only adds one more owner of the same queue
        // The queue itself is not copied
        let queue_for_user = Arc::clone(queue);

        let handle = thread::spawn(move || {
            // Simulate network or processing delay before the user submits
            thread::sleep(random_delay(user_number));

            let job = Job {
                id: format!("USER-{}-JOB", user_number),
                description: format!("Job submitted by user {}", user_number),
                estimated_time: user_number * 10,
            };

            // lock() blocks until no other thread is using the queue
            // The lock is released when the guard goes out of scope
            let mut locked_queue = queue_for_user.lock().unwrap();
            locked_queue.add(job);

            println!(
                "User {} added a job, queue length is now {}",
                user_number,
                locked_queue.len()
            );
        });

        handles.push(handle);
    }

    // Wait for all of the threads to finish
    for handle in handles {
        handle.join().unwrap();
    }
}

// Prints the final state of the shared queue
pub fn show_queue(queue: &SharedQueue) {
    let locked_queue = queue.lock().unwrap();

    println!("Final queue length: {}", locked_queue.len());

    for index in 0..locked_queue.len() {
        if let Some(job) = locked_queue.get(index) {
            println!("  {}: {} ({} minutes)", index + 1, job.id, job.estimated_time);
        }
    }
}
