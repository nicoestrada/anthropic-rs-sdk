use dotenvy::dotenv;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::io::{self, Write};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Serialize)]
struct Request {
    model: String,
    max_tokens: u32,
    messages: Vec<Message>,
}

#[derive(Serialize)]
struct Message {
    role: String,
    content: String,
}

#[derive(Deserialize)]
struct Response {
    content: Vec<ContentBlock>,
}

#[derive(Deserialize)]
struct ContentBlock {
    text: String,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenv().ok();

    let api_key = env::var("ANTHROPIC_API_KEY").expect("ANTHROPIC_API_KEY not set in .env");

    let args: Vec<String> = env::args().collect();

    // Step 1: Check if a file path was passed as argument
    let file_content = if args.len() > 1 {
        let path = &args[1];
        println!("Reading file: {path}");
        let content = fs::read_to_string(path).unwrap_or_else(|e| {
            eprintln!("Could not read file {path}: {e}");
            std::process::exit(1);
        });
        Some(content)
    } else {
        None
    };

    // Step 2: Always ask for the user's prompt interactively
    print!("You: ");
    io::stdout().flush()?;
    let mut user_prompt = String::new();
    io::stdin().read_line(&mut user_prompt)?;
    let user_prompt = user_prompt.trim();

    if user_prompt.is_empty() && file_content.is_none() {
        println!("No input provided.");
        return Ok(());
    }

    // Step 3: Build the final message to Claude
    let full_prompt = if let Some(code) = file_content {
        // Put the code in a markdown fence so Claude knows it's code
        format!(
            "{user_prompt}\n\nHere is the file content:\n\n```{}\n{}\n```",
            get_language_from_path(&args[1]),
            code.trim()
        )
    } else {
        user_prompt.to_string()
    };

    // Allow Claude extra time to process larger prompts when files are attached.
    let client = Client::builder()
        .timeout(Duration::from_secs(120))
        .build()?;

    // Track how long the network call takes so users see progress when uploads are large.
    let in_flight = Arc::new(AtomicBool::new(true));
    let timer_flag = Arc::clone(&in_flight);
    let timer_handle = thread::spawn(move || {
        let start = Instant::now();
        let mut seconds = 0u64;
        loop {
            if !timer_flag.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_secs(1));
            if !timer_flag.load(Ordering::Relaxed) {
                break;
            }
            seconds += 1;
            eprintln!("Request in-flight for {seconds}s...");
        }
        eprintln!(
            "Request finished after {:.1}s",
            start.elapsed().as_secs_f32()
        );
    });

    let response_result = client
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", api_key)
        .header("anthropic-version", "2023-06-01")
        .header("content-type", "application/json")
        .json(&Request {
            model: "claude-opus-4-5-20251101".to_string(), // or opus, haiku, etc.
            max_tokens: 4096,
            messages: vec![Message {
                role: "user".to_string(),
                content: full_prompt,
            }],
        })
        .send();

    in_flight.store(false, Ordering::Relaxed);
    if let Err(err) = timer_handle.join() {
        eprintln!("Warning: timer thread ended unexpectedly: {err:?}");
    }

    let response = response_result?;

    if !response.status().is_success() {
        let text = response.text()?;
        eprintln!("API error: {}\n", text);
        return Err("API request failed".into());
    }

    let resp: Response = response.json()?;
    println!("\nClaude:\n{}", resp.content[0].text);

    Ok(())
}

// Tiny helper to guess language for better markdown highlighting
fn get_language_from_path(path: &str) -> &str {
    if path.ends_with(".rs") {
        "rust"
    } else if path.ends_with(".py") {
        "python"
    } else if path.ends_with(".js") || path.ends_with(".ts") {
        "javascript"
    } else if path.ends_with(".html") {
        "html"
    } else if path.ends_with(".css") {
        "css"
    } else if path.ends_with(".json") {
        "json"
    } else {
        ""
    }
}
