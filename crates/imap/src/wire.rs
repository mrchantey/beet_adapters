//! The connections jobs are run on.
use crate::command::*;
use crate::reply::*;
use crate::server::*;
use crate::submission::*;
use crate::transport::*;
use beet::exports::futures_lite::AsyncRead;
use beet::exports::futures_lite::AsyncReadExt;
use beet::exports::futures_lite::AsyncWrite;
use beet::exports::futures_lite::AsyncWriteExt;
use beet::prelude::*;
use futures_rustls::TlsConnector;
use futures_rustls::rustls::pki_types::ServerName;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// Runs the jobs of one mailbox, a connection kept from one to the next.
pub(crate) struct ImapSessions {
	server: MailServer,
	kept: Mutex<Vec<ImapSession>>,
}

/// One connection, signed in.
struct ImapSession {
	wire: MailWire,
	login: MailLogin,
	/// How many commands it has run, which numbers the next.
	count: usize,
}

/// A connection that hands in one mail.
pub(crate) struct SmtpSession {
	wire: MailWire,
}

/// Bytes to and from a server, encrypted or not.
struct MailWire {
	io: Box<dyn MailIo>,
	/// Read and not yet used.
	unread: Vec<u8>,
}

trait MailIo: Send + Unpin + AsyncRead + AsyncWrite {}
impl<T: Send + Unpin + AsyncRead + AsyncWrite> MailIo for T {}

impl ImapSessions {
	/// The most connections kept, one waiting and one asking.
	const KEPT: usize = 2;

	pub fn new(server: MailServer) -> Self {
		Self {
			server,
			kept: default(),
		}
	}

	/// Run the job `request` holds, answering what the server said to each of
	/// its commands, the first refused being the last.
	pub async fn run(&self, request: Request) -> Result<Response> {
		// 1. the job
		let (parts, body) = request.into_parts();
		let login = MailLogin::of(&parts)?;
		let body = body.into_bytes().await?;
		let commands = ImapJob::commands(&body)
			.ok_or_else(|| RequestNotSent::new("the job is cut short"))?;
		// 2. a connection, one kept being asked whether it still stands
		let kept = self.take(&login);
		let kept = match kept {
			Some(mut session) => {
				let noop: &[&[u8]] = &[b"NOOP\r\n"];
				let asked = async_ext::timeout(
					MailWire::STANDING,
					session.command(noop),
				);
				match asked.await {
					Ok(Ok(reply))
						if ImapReply::refusal_in(&reply).is_none() =>
					{
						Some(session)
					}
					_ => None,
				}
			}
			None => None,
		};
		let mut session = match kept {
			Some(session) => session,
			None => match ImapSession::open(&self.server, login).await {
				Ok(Ok(session)) => session,
				Ok(Err(refusal)) => return wire_reply(refusal).xok(),
				Err(err) => {
					return Err(RequestNotSent::new(err.to_string()).into());
				}
			},
		};
		// 3. each command, until one is refused
		let mut reply = Vec::new();
		for command in commands {
			let answer = session.command(&command).await?;
			let refusal = ImapReply::refusal_in(&answer);
			reply.extend(answer);
			match refusal {
				None => {}
				Some(refusal) if refusal.word == StatusWord::Bye => {
					return wire_reply(reply).xok();
				}
				Some(_) => break,
			}
		}
		self.keep(session);
		wire_reply(reply).xok()
	}

	/// One kept that `login` signed in to.
	fn take(&self, login: &MailLogin) -> Option<ImapSession> {
		let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
		kept.retain(|session| session.login == *login);
		kept.pop()
	}

	fn keep(&self, session: ImapSession) {
		let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
		if kept.len() < Self::KEPT {
			kept.push(session);
		}
	}
}

impl ImapSession {
	/// How long to wait to be told of something, a wait being a minute at most
	/// with what surrounds it.
	const WAIT: Duration = Duration::from_secs(45);

	/// Connect and sign in, the inner error being the server's refusal of who
	/// signs in.
	async fn open(
		server: &MailServer,
		login: MailLogin,
	) -> Result<Result<Self, Vec<u8>>> {
		// 1. the greeting
		let mut session = Self {
			wire: MailWire::dial(server).await?,
			login,
			count: 0,
		};
		let greeting = session.wire.read(ImapReply::line_end).await?;
		let is_welcome = match ImapStatus::greeting(&greeting) {
			Some(StatusWord::Ok) => true,
			// one signed in already will not be encrypted, which is how
			// somebody between the two would have it
			Some(StatusWord::PreAuth) => server.privacy == MailPrivacy::Open,
			_ => false,
		};
		if !is_welcome {
			bevybail!("`{}` gave no greeting of IMAP's", server.host);
		}
		// 2. encrypted
		if server.privacy == MailPrivacy::StartTls {
			let reply = session.command(&[b"STARTTLS\r\n"]).await?;
			if ImapReply::refusal_in(&reply).is_some() {
				bevybail!("`{}` refuses to encrypt with STARTTLS", server.host);
			}
			session.wire = session.wire.encrypt(server).await?;
		}
		if ImapStatus::greeting(&greeting) == Some(StatusWord::PreAuth) {
			return Ok(session).xok();
		}
		// 3. what it can do, never as it said unencrypted
		let reply = session.command(&[b"CAPABILITY\r\n"]).await?;
		let offers = ImapReply::parse(&reply)
			.map(|reply| reply.capabilities())
			.unwrap_or_default();
		let offers = |name: &str| offers.iter().any(|offer| offer == name);
		// 4. who signs in
		let mechanism = session.login.mechanism();
		let reply = match &session.login {
			login if offers(&format!("AUTH={mechanism}")) => {
				let ask = format!("AUTHENTICATE {mechanism}\r\n");
				let proof = format!("{}\r\n", login.proof());
				session.command(&[ask.as_bytes(), proof.as_bytes()]).await?
			}
			MailLogin::Password { user, password }
				if !offers("LOGINDISABLED") =>
			{
				let job = ImapJob::new(
					ImapCommand::new("LOGIN").string(user).string(password),
				);
				session.command(&job.parts()).await?
			}
			_ => bevybail!(
				"`{}` offers no way to sign in by `{mechanism}`",
				server.host
			),
		};
		match ImapReply::refusal_in(&reply) {
			None => Ok(session).xok(),
			Some(refusal) if refusal.is_of_login() => Err(reply).xok(),
			Some(refusal) => bevybail!(
				"`{}` will not sign anybody in now: {}",
				server.host,
				refusal.text
			),
		}
	}

	/// Send a command and read all that is said until it is answered.
	async fn command(&mut self, parts: &[&[u8]]) -> Result<Vec<u8>> {
		let Some((first, rest)) = parts.split_first() else {
			bevybail!("a command holds something");
		};
		let tag = ImapJob::tag(first, self.count);
		self.count += 1;
		self.wire
			.write(&[tag.as_bytes(), b" ", first].concat())
			.await?;
		// 1. every part but the first is asked for
		let mut reply = Vec::new();
		for part in rest {
			if !self.is_asked_for_more(&tag, &mut reply).await? {
				return reply.xok();
			}
			self.wire.write(part).await?;
		}
		// 2. `IDLE` ends as it is told to
		if first.eq_ignore_ascii_case(b"IDLE\r\n") {
			if !self.is_asked_for_more(&tag, &mut reply).await? {
				return reply.xok();
			}
			self.wait_for_change(&mut reply).await?;
			self.wire.write(b"DONE\r\n").await?;
		}
		// 3. the rest, one more question being why a proof was refused
		while self.is_asked_for_more(&tag, &mut reply).await? {
			self.wire.write(b"\r\n").await?;
		}
		reply.xok()
	}

	/// Read into `reply` until the server asks for more, `false` where it
	/// answered `tag` or hung up instead.
	async fn is_asked_for_more(
		&mut self,
		tag: &str,
		reply: &mut Vec<u8>,
	) -> Result<bool> {
		loop {
			let line = self.wire.read(ImapReply::line_end).await?;
			if line.starts_with(b"+") {
				return true.xok();
			}
			let is_end = line
				.strip_prefix(tag.as_bytes())
				.is_some_and(|rest| rest.starts_with(b" "))
				|| ImapStatus::greeting(&line) == Some(StatusWord::Bye);
			reply.extend(line);
			if reply.len() > MailWire::MOST {
				bevybail!("the server said more than is read");
			}
			if is_end {
				return false.xok();
			}
		}
	}

	/// Read into `reply` until a line tells of a mail, or for as long as is
	/// waited.
	async fn wait_for_change(&mut self, reply: &mut Vec<u8>) -> Result {
		let wire = &mut self.wire;
		let told = async {
			loop {
				let line = wire.read_patiently(ImapReply::line_end).await?;
				let status = ImapStatus::greeting(&line);
				reply.extend(line);
				match status {
					Some(StatusWord::Bye) => {
						bevybail!("the server hung up")
					}
					// `* OK Still here`
					Some(_) => {}
					None => return OK,
				}
			}
		};
		match async_ext::timeout(Self::WAIT, told).await {
			Ok(told) => told,
			Err(_) => OK,
		}
	}
}

impl SmtpSession {
	/// The most a command's line holds, its end among it
	/// ([RFC 5321](https://www.rfc-editor.org/rfc/rfc5321.html#section-4.5.3.1.4)).
	const LINE: usize = 512;

	/// Hand in the mail `request` holds, answering what the server said to each
	/// command of its envelope and to the mail itself.
	///
	/// # Errors
	/// Errors with a [`RequestNotSent`] wherever the mail cannot have been
	/// taken, which it is only once its last line has been sent.
	pub async fn run(
		server: &MailServer,
		request: Request,
	) -> Result<Response> {
		let not_sent = |err: BevyError| -> BevyError {
			RequestNotSent::new(err.to_string()).into()
		};
		let (parts, body) = request.into_parts();
		let login = MailLogin::of(&parts)?;
		let body = body.into_bytes().await?;
		let (envelope, data) = SmtpJob::parts(&body)
			.ok_or_else(|| RequestNotSent::new("the job is cut short"))?;
		// 1. who sends, and to whom
		let (mut session, hello) =
			match Self::open(server, &login).await.map_err(not_sent)? {
				Ok(opened) => opened,
				Err(refusal) => return wire_reply(refusal).xok(),
			};
		// eight bits go only where a server says it takes them
		// (https://www.rfc-editor.org/rfc/rfc6152.html#section-3)
		if !data.is_ascii() && hello.offer("8BITMIME").is_none() {
			session.leave().await;
			return Err(not_sent(bevyhow!(
				"`{}` takes no mail written in more than plain letters",
				server.host
			)));
		}
		let mut reply = Vec::new();
		let data_command = b"DATA\r\n".as_slice();
		for command in envelope.into_iter().chain([data_command]) {
			let command = Self::offered(command, &hello);
			let answer = session.command(&command).await.map_err(not_sent)?;
			reply.extend(&answer);
			let code = SmtpAnswer::parse(&answer)
				.map(|answer| answer.code)
				.unwrap_or_default();
			let is_right = match command == data_command {
				true => code == 354,
				false => (200..300).contains(&code),
			};
			if !is_right {
				// all are sent to or none
				session.leave().await;
				return match code {
					400.. => wire_reply(reply).xok(),
					_ => Err(not_sent(bevyhow!(
						"`{}` answered what is no SMTP",
						server.host
					))),
				};
			}
		}
		// 2. what, after which it may have been taken
		reply.extend(session.command(data).await?);
		session.leave().await;
		wire_reply(reply).xok()
	}

	/// Connect and sign in, with what the server says it can do. The inner
	/// error is its refusal.
	async fn open(
		server: &MailServer,
		login: &MailLogin,
	) -> Result<Result<(Self, SmtpAnswer), Vec<u8>>> {
		let mut session = Self {
			wire: MailWire::dial(server).await?,
		};
		// 1. the greeting, and what it can do, never as it said unencrypted
		let greeting = session.wire.read(SmtpReply::answer_end).await?;
		if !greeting.starts_with(b"220") {
			bevybail!("`{}` gave no greeting of SMTP's", server.host);
		}
		let mut hello = session.hello(server).await?;
		if server.privacy == MailPrivacy::StartTls {
			let answer = session.command(b"STARTTLS\r\n").await?;
			if !answer.starts_with(b"220") {
				bevybail!("`{}` refuses to encrypt with STARTTLS", server.host);
			}
			session.wire = session.wire.encrypt(server).await?;
			hello = session.hello(server).await?;
		}
		// 2. who sends
		let mechanism = login.mechanism();
		let offers = hello.offer("AUTH").unwrap_or_default();
		let offers = |name: &str| offers.iter().any(|offer| offer == name);
		let answer = match login {
			login if offers(mechanism) => {
				let answer =
					session.authenticate(mechanism, &login.proof()).await?;
				match answer.starts_with(b"334") {
					// why it is refused, which is told once this is said
					true => session.command(b"\r\n").await?,
					false => answer,
				}
			}
			MailLogin::Password { user, password } if offers("LOGIN") => {
				let mut answer = session.command(b"AUTH LOGIN\r\n").await?;
				for word in [user, password] {
					if answer.starts_with(b"334") {
						let word = format!("{}\r\n", BASE64.encode(word));
						answer = session.command(word.as_bytes()).await?;
					}
				}
				answer
			}
			// this machine's own may ask nobody who they are
			_ if server.privacy == MailPrivacy::Open => b"235 \r\n".to_vec(),
			_ => bevybail!(
				"`{}` offers no way to sign in by `{mechanism}`",
				server.host
			),
		};
		match SmtpAnswer::parse(&answer).map(|answer| answer.code) {
			Some(200..=299) => Ok((session, hello)).xok(),
			Some(400..) => Err(answer).xok(),
			_ => bevybail!("`{}` answered what is no SMTP", server.host),
		}
	}

	/// The proof goes with `AUTH` where the line has room for it, else once it
	/// is asked for
	/// ([RFC 4954](https://www.rfc-editor.org/rfc/rfc4954.html#section-4)).
	async fn authenticate(
		&mut self,
		mechanism: &str,
		proof: &str,
	) -> Result<Vec<u8>> {
		let ask = format!("AUTH {mechanism} {proof}\r\n");
		if ask.len() <= Self::LINE {
			return self.command(ask.as_bytes()).await;
		}
		let ask = format!("AUTH {mechanism}\r\n");
		let answer = self.command(ask.as_bytes()).await?;
		match answer.starts_with(b"334") {
			true => self.command(format!("{proof}\r\n").as_bytes()).await,
			false => answer.xok(),
		}
	}

	/// Say hello as a machine with no name of its own does.
	async fn hello(&mut self, server: &MailServer) -> Result<SmtpAnswer> {
		let answer = self.command(b"EHLO [127.0.0.1]\r\n").await?;
		SmtpAnswer::parse(&answer)
			.filter(|answer| answer.code == 250)
			.ok_or_else(|| {
				bevyhow!("`{}` does not say what it can do", server.host)
			})
	}

	/// `command` without the parameters the server does not know.
	fn offered(command: &[u8], hello: &SmtpAnswer) -> Vec<u8> {
		if !command.starts_with(b"MAIL ") {
			return command.to_vec();
		}
		let text = String::from_utf8_lossy(command);
		let words = text
			.split_ascii_whitespace()
			.filter(|word| match word.split_once('=') {
				Some(("SIZE", _)) => hello.offer("SIZE").is_some(),
				Some(("BODY", _)) => hello.offer("8BITMIME").is_some(),
				_ => true,
			})
			.collect::<Vec<_>>();
		format!("{}\r\n", words.join(" ")).into_bytes()
	}

	async fn command(&mut self, command: &[u8]) -> Result<Vec<u8>> {
		self.wire.write(command).await?;
		self.wire.read(SmtpReply::answer_end).await
	}

	/// Whatever comes of saying so, the mail has been answered for.
	async fn leave(mut self) { self.wire.write(b"QUIT\r\n").await.ok(); }
}

impl MailWire {
	/// How long a server may take over its next bytes. SMTP has a server take
	/// up to ten minutes over a mail
	/// ([RFC 5321](https://www.rfc-editor.org/rfc/rfc5321.html#section-4.5.3.2)).
	const PATIENCE: Duration = Duration::from_secs(10 * 60);
	const DIAL: Duration = Duration::from_secs(30);
	/// How long one kept may take to say it still stands.
	const STANDING: Duration = Duration::from_secs(10);
	/// The most that is held of one answer, four times the largest mail a host
	/// takes.
	const MOST: usize = 256 * 1024 * 1024;

	async fn dial(server: &MailServer) -> Result<Self> {
		let host = server.host.trim_matches(['[', ']']);
		let io = async_ext::timeout(
			Self::DIAL,
			AsyncIoDialer.dial(host, server.port),
		)
		.await
		.map_err(|_| bevyhow!("`{host}` does not answer"))??;
		let wire = Self {
			io: Box::new(io),
			unread: Vec::new(),
		};
		match server.privacy {
			MailPrivacy::Tls => wire.encrypt(server).await,
			MailPrivacy::StartTls | MailPrivacy::Open => wire.xok(),
		}
	}

	/// The same connection, encrypted from here on.
	///
	/// # Errors
	/// Errors where something was said past the last answer, which somebody
	/// between the two would have taken for the server's own.
	async fn encrypt(self, server: &MailServer) -> Result<Self> {
		let host = server.host.trim_matches(['[', ']']);
		if !self.unread.is_empty() {
			bevybail!("`{host}` spoke before it was encrypted");
		}
		let config = server.trust.rustls_client_config()?;
		let name = ServerName::try_from(host.to_string())?;
		let connect =
			TlsConnector::from(Arc::new(config)).connect(name, self.io);
		let io = async_ext::timeout(Self::DIAL, connect)
			.await
			.map_err(|_| bevyhow!("`{host}` does not finish encrypting"))??;
		Self {
			io: Box::new(io),
			unread: Vec::new(),
		}
		.xok()
	}

	async fn write(&mut self, bytes: &[u8]) -> Result {
		self.io.write_all(bytes).await?;
		self.io.flush().await?;
		OK
	}

	/// The next answer, `end` finding where it ends.
	async fn read(
		&mut self,
		end: fn(&[u8]) -> Option<usize>,
	) -> Result<Vec<u8>> {
		async_ext::timeout(Self::PATIENCE, self.read_patiently(end))
			.await
			.map_err(|_| bevyhow!("the server went quiet"))?
	}

	/// As [`Self::read`], however long it takes. Dropped before it is done, it
	/// loses nothing of what was read.
	async fn read_patiently(
		&mut self,
		end: fn(&[u8]) -> Option<usize>,
	) -> Result<Vec<u8>> {
		let mut chunk = vec![0; 16 * 1024];
		loop {
			if let Some(end) = end(&self.unread) {
				let rest = self.unread.split_off(end);
				return core::mem::replace(&mut self.unread, rest).xok();
			}
			if self.unread.len() > Self::MOST {
				bevybail!("the server said more than is read");
			}
			match self.io.read(&mut chunk).await? {
				0 => bevybail!("the server hung up"),
				read => self.unread.extend(&chunk[..read]),
			}
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use crate::prelude::*;
	use beet::exports::futures_lite::future;
	// named, since beet's prelude holds another
	use beet_adapters_core::prelude::MailAddress;

	const PASSWORD: &str = "Basic YW5uOnNlY3JldA==";
	/// `\0ann\0secret`
	const PROOF: &str = "AGFubgBzZWNyZXQ=\r\n";
	const PIN: &str = "sha256//AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

	/// A server that says each answer once it has been told what goes before it,
	/// byte for byte, then hangs up.
	struct ScriptedServer {
		listener: AsyncIoListener,
		script: Vec<(&'static str, &'static str)>,
	}

	impl ScriptedServer {
		fn new(script: &[(&'static str, &'static str)]) -> Self {
			Self {
				listener: AsyncIoListener::bind_loopback().unwrap(),
				script: script.to_vec(),
			}
		}

		fn server(
			&self,
			protocol: MailProtocol,
			pin: Option<&str>,
		) -> MailServer {
			let addr = self.listener.local_addr().unwrap();
			let scheme = match protocol {
				MailProtocol::Imap => "imap",
				MailProtocol::Smtp => "smtp",
			};
			MailServer::parse(protocol, &format!("{scheme}://{addr}"), pin)
				.unwrap()
		}

		async fn serve(self) {
			let mut stream = self.listener.accept().await.unwrap();
			for (told, answer) in self.script {
				let mut heard = vec![0; told.len()];
				AsyncReadExt::read_exact(&mut stream, &mut heard)
					.await
					.unwrap();
				String::from_utf8(heard).unwrap().xpect_eq(told);
				AsyncWriteExt::write_all(&mut stream, answer.as_bytes())
					.await
					.unwrap();
			}
		}
	}

	fn request(authorization: &str, body: impl Into<Vec<u8>>) -> Request {
		Request::post("")
			.with_header_raw("authorization", authorization)
			.with_header_raw(MailLogin::USER, "ann")
			.with_body(body.into())
	}

	async fn said(response: Result<Response>) -> String {
		response.unwrap().text().await.unwrap()
	}

	/// Signs in once, waits to be asked for a literal, and runs the next job on
	/// the connection it has.
	#[beet::test]
	async fn runs_jobs_on_one_connection() {
		let server = ScriptedServer::new(&[
			("", "* OK [CAPABILITY LOGINDISABLED] Ready\r\n"),
			(
				"capability0 CAPABILITY\r\n",
				concat!(
					"* CAPABILITY IMAP4rev1 AUTH=PLAIN\r\n",
					"capability0 OK Done\r\n"
				),
			),
			("authenticate1 AUTHENTICATE PLAIN\r\n", "+ \r\n"),
			(PROOF, "* 1 EXISTS\r\nauthenticate1 OK Welcome\r\n"),
			("append2 APPEND \"Drafts\" {4}\r\n", "+ Go on\r\n"),
			("a\r\nb\r\n", "append2 OK Done\r\n"),
			("noop3 NOOP\r\n", "noop3 OK Done\r\n"),
			("select4 SELECT \"x\"\r\n", "select4 NO None\r\n"),
		]);
		let sessions =
			ImapSessions::new(server.server(MailProtocol::Imap, None));
		let jobs = async {
			said(
				sessions
					.run(request(
						PASSWORD,
						"APPEND \"Drafts\" {4}\r\na\r\nb\r\n",
					))
					.await,
			)
			.await
			.xpect_eq("append2 OK Done\r\n");
			// the first refused ends it
			said(
				sessions
					.run(request(PASSWORD, "SELECT \"x\"\r\nNOOP\r\n"))
					.await,
			)
			.await
			.xpect_eq("select4 NO None\r\n");
		};
		future::zip(server.serve(), jobs).await;
	}

	/// A token refused is told of as the server has it, which is asked for by
	/// an empty line.
	#[beet::test]
	async fn answers_who_is_refused() {
		let proof = "dXNlcj1hbm4BYXV0aD1CZWFyZXIgdG9rZW4BAQ==\r\n";
		let server = ScriptedServer::new(&[
			("", "* OK Ready\r\n"),
			(
				"capability0 CAPABILITY\r\n",
				concat!(
					"* CAPABILITY IMAP4rev1 AUTH=XOAUTH2\r\n",
					"capability0 OK Done\r\n"
				),
			),
			("authenticate1 AUTHENTICATE XOAUTH2\r\n", "+ \r\n"),
			(proof, "+ eyJzdGF0dXMiOiI0MDEifQ==\r\n"),
			("\r\n", "authenticate1 NO SASL failed\r\n"),
		]);
		let sessions =
			ImapSessions::new(server.server(MailProtocol::Imap, None));
		let job = sessions.run(request("Bearer token", "NOOP\r\n"));
		let (_, answer) = future::zip(server.serve(), job).await;
		let answer = said(answer).await;
		answer.as_str().xpect_eq("authenticate1 NO SASL failed\r\n");
		ImapReader
			.read("x", StatusCode::OK, &default(), answer.as_bytes())
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::Unauthorized);
	}

	/// An older server takes a plain `LOGIN`, and a wait ends as a mail comes.
	#[beet::test]
	async fn waits_until_told() {
		let server = ScriptedServer::new(&[
			("", "* OK Ready\r\n"),
			(
				"capability0 CAPABILITY\r\n",
				"* CAPABILITY IMAP4rev1\r\ncapability0 OK Done\r\n",
			),
			("login1 LOGIN \"ann\" \"secret\"\r\n", "login1 OK Done\r\n"),
			(
				"idle2 IDLE\r\n",
				"+ idling\r\n* OK Still here\r\n* 5 EXISTS\r\n",
			),
			("DONE\r\n", "idle2 OK Done\r\n"),
		]);
		let sessions =
			ImapSessions::new(server.server(MailProtocol::Imap, None));
		let job = sessions.run(request(PASSWORD, "IDLE\r\n"));
		let (_, answer) = future::zip(server.serve(), job).await;
		said(answer)
			.await
			.xpect_eq("* OK Still here\r\n* 5 EXISTS\r\nidle2 OK Done\r\n");
	}

	/// Nobody between the two may slip a word in before it is encrypted, nor
	/// have the password sent without.
	#[beet::test]
	async fn encrypts_before_it_signs_in() {
		for (script, error) in [
			(
				vec![
					("", "* OK Ready\r\n"),
					(
						"starttls0 STARTTLS\r\n",
						"starttls0 OK Go\r\n* CAPABILITY AUTH=PLAIN\r\n",
					),
				],
				"spoke before it was encrypted",
			),
			(
				vec![
					("", "* OK Ready\r\n"),
					("starttls0 STARTTLS\r\n", "starttls0 BAD What\r\n"),
				],
				"refuses to encrypt",
			),
			(vec![("", "* PREAUTH Ready\r\n")], "no greeting"),
		] {
			let server = ScriptedServer::new(&script);
			let sessions =
				ImapSessions::new(server.server(MailProtocol::Imap, Some(PIN)));
			let job = sessions.run(request(PASSWORD, "NOOP\r\n"));
			let (_, answer) = future::zip(server.serve(), job).await;
			let err = answer.unwrap_err();
			err.is::<RequestNotSent>().xpect_true();
			err.to_string().xpect_contains(error);
		}
	}

	fn mail() -> Vec<u8> {
		let ann = MailAddress::new("ann@example.com");
		SmtpJob::request(&ann, &[ann.clone()], b"Subject: x\r\n\r\n.\r\n")
			.unwrap()
			.body
			.try_into_bytes()
			.unwrap()
			.to_vec()
	}

	/// The words before a mail itself, `size` as the server knows it.
	fn hello(size: bool) -> Vec<(&'static str, &'static str)> {
		vec![
			("", "220 mail.example.com ESMTP\r\n"),
			("EHLO [127.0.0.1]\r\n", match size {
				true => {
					"250-mail.example.com\r\n250-SIZE\r\n250 AUTH PLAIN\r\n"
				}
				false => "250-mail.example.com\r\n250 AUTH LOGIN\r\n",
			}),
		]
	}

	#[beet::test]
	async fn hands_in_a_mail() {
		let mut script = hello(true);
		script.extend([
			("AUTH PLAIN AGFubgBzZWNyZXQ=\r\n", "235 2.7.0 Welcome\r\n"),
			("MAIL FROM:<ann@example.com> SIZE=17\r\n", "250 OK\r\n"),
			("RCPT TO:<ann@example.com>\r\n", "250 OK\r\n"),
			("DATA\r\n", "354 Go on\r\n"),
			("Subject: x\r\n\r\n..\r\n.\r\n", "250 Queued\r\n"),
			("QUIT\r\n", "221 Bye\r\n"),
		]);
		let server = ScriptedServer::new(&script);
		let to = server.server(MailProtocol::Smtp, None);
		let job = SmtpSession::run(&to, request(PASSWORD, mail()));
		let (_, answer) = future::zip(server.serve(), job).await;
		said(answer)
			.await
			.xpect_eq("250 OK\r\n250 OK\r\n354 Go on\r\n250 Queued\r\n");
	}

	/// A proof too long for a command's line is sent once it is asked for.
	#[beet::test]
	async fn sends_a_long_proof_apart() {
		let password = "x".repeat(400);
		let authorization =
			format!("Basic {}", BASE64.encode(format!("ann:{password}")));
		let proof: &'static str =
			format!("{}\r\n", BASE64.encode(format!("\0ann\0{password}")))
				.leak();
		let mut script = hello(true);
		script.extend([
			("AUTH PLAIN\r\n", "334 \r\n"),
			(proof, "235 2.7.0 Welcome\r\n"),
			("MAIL FROM:<ann@example.com> SIZE=17\r\n", "250 OK\r\n"),
			("RCPT TO:<ann@example.com>\r\n", "250 OK\r\n"),
			("DATA\r\n", "354 Go on\r\n"),
			("Subject: x\r\n\r\n..\r\n.\r\n", "250 Queued\r\n"),
			("QUIT\r\n", "221 Bye\r\n"),
		]);
		let server = ScriptedServer::new(&script);
		let to = server.server(MailProtocol::Smtp, None);
		let job = SmtpSession::run(&to, request(&authorization, mail()));
		let (_, answer) = future::zip(server.serve(), job).await;
		said(answer).await.xpect_contains("250 Queued");
	}

	#[beet::test]
	async fn sends_no_eight_bits_unoffered() {
		let ann = MailAddress::new("ann@example.com");
		let body =
			SmtpJob::request(&ann, &[ann.clone()], "caf\u{e9}".as_bytes())
				.unwrap()
				.body
				.try_into_bytes()
				.unwrap()
				.to_vec();
		let mut script = hello(true);
		script.extend([
			("AUTH PLAIN AGFubgBzZWNyZXQ=\r\n", "235 2.7.0 Welcome\r\n"),
			("QUIT\r\n", "221 Bye\r\n"),
		]);
		let server = ScriptedServer::new(&script);
		let to = server.server(MailProtocol::Smtp, None);
		let job = SmtpSession::run(&to, request(PASSWORD, body));
		let (_, answer) = future::zip(server.serve(), job).await;
		answer.unwrap_err().is::<RequestNotSent>().xpect_true();
	}

	/// Lost before its last line a mail was not sent, and after it nobody
	/// knows.
	#[beet::test]
	async fn says_whether_it_was_sent() {
		let mut script = hello(false);
		script.extend([
			("AUTH LOGIN\r\n", "334 VXNlcm5hbWU6\r\n"),
			("YW5u\r\n", "334 UGFzc3dvcmQ6\r\n"),
			("c2VjcmV0\r\n", "235 Welcome\r\n"),
			("MAIL FROM:<ann@example.com>\r\n", "250 OK\r\n"),
			("RCPT TO:<ann@example.com>\r\n", "250 OK\r\n"),
			("DATA\r\n", "354 Go on\r\n"),
			("Subject: x\r\n\r\n..\r\n.\r\n", ""),
		]);
		for (count, is_not_sent) in
			[(4, true), (7, true), (script.len(), false)]
		{
			let server = ScriptedServer::new(&script[..count]);
			let to = server.server(MailProtocol::Smtp, None);
			let job = SmtpSession::run(&to, request(PASSWORD, mail()));
			let (_, answer) = future::zip(server.serve(), job).await;
			answer
				.unwrap_err()
				.is::<RequestNotSent>()
				.xpect_eq(is_not_sent);
		}
	}
}
