//! Starting value of a new edge group, suggested while typing its key.

/// Edge group suggested as a new entry of `thing_dependencies` or
/// `thing_interactions`.
///
/// # Examples
///
/// The entry, with the key typed 2 spaces deep:
///
/// ```yaml
/// thing_dependencies:
///   edge_dep__t_a__t_b:
///     kind: sequence
///     things: [t_a, t_b]
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EdgeGroupTemplate {
    /// ID of the edge group, e.g. `"edge_dep__t_a__t_b"`.
    pub edge_group_id: String,
    /// IDs of the things that the edge group connects, e.g. `["t_a", "t_b"]`.
    ///
    /// Contains at most 2 IDs, and is empty when the document does not define
    /// any things.
    pub thing_ids: Vec<String>,
}

impl EdgeGroupTemplate {
    /// Returns the YAML that replaces the key being typed.
    ///
    /// The first line continues from the cursor, so only the following lines
    /// are indented.
    ///
    /// # Parameters
    ///
    /// * `key_indent`: number of spaces before the key, e.g. `2`. The key is
    ///   one level below a top level map, so `key_indent` is also the size of
    ///   one indentation level.
    pub fn insert_text(&self, key_indent: usize) -> String {
        let Self {
            edge_group_id,
            thing_ids,
        } = self;
        let value_indent = " ".repeat(key_indent * 2);
        let thing_ids = thing_ids.join(", ");

        format!(
            "{edge_group_id}:\n\
            {value_indent}kind: sequence\n\
            {value_indent}things: [{thing_ids}]"
        )
    }
}
