//! What monday is asked, each a GraphQL document and the name it goes by.

/// The fields an item is read as a task by, one spelling of them for every
/// document answering one.
macro_rules! task_fields {
	() => {
		"id name state updated_at url board { id } column_values(types: [status, people, date]) { id value ... on StatusValue { index label is_done } ... on PeopleValue { persons_and_teams { id kind } } }"
	};
}

/// The fields a board is read by.
macro_rules! board_fields {
	() => {
		"id name type hierarchy_type columns { id title type archived settings }"
	};
}

/// A document, sent under its operation's name.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Document {
	pub operation: &'static str,
	pub text: &'static str,
}

/// Each document, by the
/// [API reference](https://developer.monday.com/api-reference/reference/about-the-api-reference).
pub(crate) mod documents {
	use super::Document;

	macro_rules! document {
		($(#[$meta:meta])* $name:ident, $operation:literal, $kind:literal, $($text:expr),+) => {
			$(#[$meta])*
			pub const $name: Document = Document {
				operation: $operation,
				text: concat!($kind, " ", $operation, $($text),+),
			};
		};
	}

	document!(READ_ME, "ReadMe", "query", " { me { id name } }");
	document!(
		LIST_BOARDS,
		"ListBoards",
		"query",
		"($limit: Int!, $page: Int!) { boards(limit: $limit, page: $page) { id name type hierarchy_type } }"
	);
	document!(
		READ_BOARD,
		"ReadBoard",
		"query",
		"($board: ID!) { boards(ids: [$board]) { ",
		board_fields!(),
		" } }"
	);
	document!(
		LIST_TASKS,
		"ListTasks",
		"query",
		"($board: ID!, $limit: Int!, $query: ItemsQuery) { boards(ids: [$board]) { ",
		board_fields!(),
		" items_page(limit: $limit, query_params: $query) { cursor items { ",
		task_fields!(),
		" } } } }"
	);
	document!(
		/// The board beside them, since what its columns are is told nowhere
		/// in an item.
		LIST_MORE_TASKS,
		"ListMoreTasks",
		"query",
		"($board: ID!, $limit: Int!, $cursor: String!) { boards(ids: [$board]) { ",
		board_fields!(),
		" } next_items_page(limit: $limit, cursor: $cursor) { cursor items { ",
		task_fields!(),
		" } } }"
	);
	document!(
		/// A page of each group, since monday
		/// [sorts within a group](https://developer.monday.com/api-reference/reference/items-page).
		LIST_CHANGED,
		"ListChanged",
		"query",
		"($board: ID!, $limit: Int!, $query: ItemsQuery) { boards(ids: [$board]) { groups { items_page(limit: $limit, query_params: $query) { cursor items { id updated_at } } } } }"
	);
	document!(
		LIST_MORE_CHANGED,
		"ListMoreChanged",
		"query",
		"($limit: Int!, $cursor: String!) { next_items_page(limit: $limit, cursor: $cursor) { cursor items { id updated_at } } }"
	);
	document!(
		READ_TASK,
		"ReadTask",
		"query",
		"($board: ID!, $item: ID!) { boards(ids: [$board]) { ",
		board_fields!(),
		" } items(ids: [$item], exclude_nonactive: true) { ",
		task_fields!(),
		" } }"
	);
	document!(
		READ_DESCRIPTION,
		"ReadDescription",
		"query",
		"($item: ID!) { items(ids: [$item], exclude_nonactive: true) { id board { id } description { id blocks { id type content } } } }"
	);
	document!(
		LIST_USERS,
		"ListUsers",
		"query",
		"($limit: Int!, $page: Int!) { users(limit: $limit, page: $page, user_kind: { in: [BASIC, AGENT_MEMBER] }) { id name kind } }"
	);
	document!(LIST_TEAMS, "ListTeams", "query", " { teams { id name } }");
	document!(
		/// Those deactivated since among them.
		NAME_ASSIGNEES,
		"NameAssignees",
		"query",
		"($users: [ID!], $teams: [ID!], $has_users: Boolean!, $has_teams: Boolean!, $limit: Int!) { users(ids: $users, limit: $limit, status: [ACTIVE, INACTIVE, PENDING]) @include(if: $has_users) { id name } teams(ids: $teams) @include(if: $has_teams) { id name } }"
	);
	document!(
		CREATE_TASK,
		"CreateTask",
		"mutation",
		"($board: ID!, $title: String!, $values: JSON) { task: create_item(board_id: $board, item_name: $title, column_values: $values) { ",
		task_fields!(),
		" } }"
	);
	document!(
		CHANGE_TASK,
		"ChangeTask",
		"mutation",
		"($board: ID!, $item: ID!, $values: JSON!) { task: change_multiple_column_values(board_id: $board, item_id: $item, column_values: $values) { ",
		task_fields!(),
		" } }"
	);
	document!(
		DESCRIBE_TASK,
		"DescribeTask",
		"mutation",
		"($item: ID!, $markdown: String!) { set_item_description_content(item_id: $item, markdown: $markdown) { success error } }"
	);
	document!(
		ARCHIVE_TASK,
		"ArchiveTask",
		"mutation",
		"($item: ID!) { archive_item(item_id: $item) { id } }"
	);
}
