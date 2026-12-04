use super::{*, undo::AnbCommand};

use std::{borrow::Cow, mem, ops::Deref};
use thunderdome::Arena;

impl Deref for Anb {
	type Target = AnbWithoutUndo;
	
	fn deref(&self) -> &AnbWithoutUndo {
		&self.inner
	}
}

impl AnbWithoutUndo {
	pub fn get_header(&self) -> &Header {
		&self.header
	}
	
	pub fn get_node(&self, id: NodeId) -> Option<&Node> {
		self.node_arena.get(id.0)
	}
	
	pub fn iter_nodes(&self) -> impl Iterator<Item = (NodeId, &Node)> + '_ {
		self.node_arena.iter().map(|(index, node)| (NodeId(index), node))
	}
	
	pub fn node_parent(&self, node: NodeId) -> Option<NodeId> {
		self.get_node(node).and_then(|n| n.parent)
	}
	
	pub fn node_children(&self, node: NodeId) -> &[NodeId] {
		self.get_node(node).map_or(&[], |n| &n.children)
	}
	
	pub fn change_node_parent(&mut self, node: NodeId, dest: ChangeParentDest) {
		// important that the old link is broken first; it could incorrectly break the just-created link if it was done second and the old and new parents were the same
		let old_parent = self.node_parent(node).unwrap();
		self.break_parent_to_child_link(old_parent, node);
		
		// determine where the new child link should be placed
		let (new_parent, new_child_index) = match dest {
			ChangeParentDest::FirstChild(new_parent) => {
				(new_parent, 0)
			},
			ChangeParentDest::LastChild(new_parent) => {
				(new_parent, self.node_children(new_parent).len())
			},
			ChangeParentDest::Before(new_sibling) => {
				let new_parent = self.node_parent(new_sibling).unwrap();
				(new_parent, self.node_children(new_parent).iter().position(|&x| x == new_sibling).unwrap())
			},
			ChangeParentDest::After(new_sibling) => {
				let new_parent = self.node_parent(new_sibling).unwrap();
				(new_parent, self.node_children(new_parent).iter().position(|&x| x == new_sibling).unwrap() + 1)
			},
		};
		
		// set the new child and parent links
		self.node_arena.get_mut(node.0).unwrap().parent = Some(new_parent);
		self.node_arena.get_mut(new_parent.0).unwrap().children.insert(new_child_index, node);
	}
	
	fn break_parent_to_child_link(&mut self, parent: NodeId, child: NodeId) {
		if let Some(parent_mut) = self.node_arena.get_mut(parent.0) {
			if let Some(child_link_index) = parent_mut.children.iter().position(|&x| x == child) {
				parent_mut.children.remove(child_link_index);
			}
		}
	}
}

impl Anb {
	pub(super) fn from_parts(header: Header, node_arena: Arena<Node>) -> Self {
		Self {
			inner: AnbWithoutUndo { header, node_arena },
			undo: undo_2::Commands::new(),
		}
	}
	
	pub fn can_undo(&self) -> bool {
		self.undo.current_command_index() != None
	}
	
	pub fn can_redo(&self) -> bool {
		match self.undo.len() {
			0 => false,
			len => self.undo.current_command_index() != Some(len - 1),
		}
	}
	
	pub fn undo(&mut self) {
		for action in self.undo.undo() {
			self.inner.interpret_action(action);
		}
	}
	
	pub fn redo(&mut self) {
		for action in self.undo.redo() {
			self.inner.interpret_action(action);
		}
	}
	
	pub fn undo_history_strings(&self) -> Vec<Cow<'static, str>> {
		self.undo.iter().map(|item| {
			use undo_2::CommandItem;
			match item {
				CommandItem::Command(command) => command.description(),
				CommandItem::Undo(x) => match x + 1 {
					1 => "Undo 1 action".into(),
					action_count => format!("Undo {action_count} actions").into(),
				},
			}
		}).collect()
	}
	
	pub fn undo_history_index(&self) -> Option<usize> {
		self.undo.current_command_index()
	}
	
	pub fn undo_go_to_index(&mut self, index: usize) {
		for action in self.undo.undo_or_redo_to_index(index) {
			self.inner.interpret_action(action);
		}
	}
	
	pub fn edit_header_props(&mut self, new: Header) {
		let old = mem::replace(&mut self.inner.header, new.clone());
		self.undo.push(AnbCommand::EditHeaderProps { old, new });
	}
	
	pub fn edit_node_props(&mut self, id: NodeId, new: NodeData) {
		let old = mem::replace(&mut self.inner.node_arena[id.0].data, new.clone());
		self.undo.push(AnbCommand::EditNodeProps { id, old, new });
	}
	
	pub fn edit_reparent(&mut self, dest: ChangeParentDest, children_ids: &[NodeId]) {
		self.undo.reserve(children_ids.len());
		
		// destination that changes for each moved node; first node is placed at overall destination, each subsequent node is placed after its predecessor
		let mut next_dest = dest;
		
		for &child in children_ids {
			let command = AnbCommand::build_reparent(&self.inner, next_dest, child);
			self.inner.interpret_action((undo_2::Action::Do, &command));
			self.undo.push(command);
			next_dest = ChangeParentDest::After(child);
		}
	}
	
	pub fn edit_create_data_block(&mut self, node_id: NodeId) {
		let command = AnbCommand::CreateDataBlock { node: node_id };
		self.inner.interpret_action((undo_2::Action::Do, &command));
		self.undo.push(command);
	}
	
	pub fn edit_remove_data_block(&mut self, node_id: NodeId) {
		let command = AnbCommand::RemoveDataBlock { node: node_id };
		self.inner.interpret_action((undo_2::Action::Do, &command));
		self.undo.push(command);
	}
	
	pub fn edit_replace_texture_data(&mut self, node_id: NodeId, size: [u32; 2], wflz: Vec<u8>) {
		match &mut self.inner.node_arena[node_id.0].data {
			NodeData::Texture(tex) => {
				let new = ArcBytes::attach_to_cart(std::sync::Arc::new(wflz), |cart| &cart[..]);
				let data_block = tex.data_block.get_or_insert_default();
				let old_width = mem::replace(&mut tex.width, size[0]);
				let old_height = mem::replace(&mut tex.height, size[1]);
				// this is actually wrong. does not do the right thing with a None
				let old = mem::replace(&mut data_block.data, new.clone());
				self.undo.push(AnbCommand::ReplaceTextureData {
					node_id, old, new,
					old_size: [old_width, old_height], new_size: size,
				});
			},
			_ => { println!("edit_replace_texture_data: not texture node"); },
		}
	}
	
	pub fn edit_replace_data_block_data(&mut self, node_id: NodeId, data: Vec<u8>) {
		let old = self.get_node(node_id).unwrap().data.data_block().unwrap().data.clone();
		let new = ArcBytes::attach_to_cart(std::sync::Arc::new(data), |cart| &cart[..]);
		let command = AnbCommand::ReplaceDataBlockData { node_id, old, new };
		self.inner.interpret_action((undo_2::Action::Do, &command));
		self.undo.push(command);
	}
}

impl NodeData {
	pub fn data_block(&self) -> Option<&DataBlock> {
		match self {
			Self::Texture(n) => n.data_block.as_ref(),
			Self::Vertex(n) => n.data_block.as_ref(),
			Self::MetaString(n) => n.data_block.as_ref(),
			Self::MetaTable(n) => n.data_block.as_ref(),
			Self::Animation(n) => n.data_block.as_ref(),
			_ => None,
		}
	}
	
	pub fn data_block_mut(&mut self) -> Option<&mut DataBlock> {
		match self {
			Self::Texture(n) => n.data_block.as_mut(),
			Self::Vertex(n) => n.data_block.as_mut(),
			Self::MetaString(n) => n.data_block.as_mut(),
			Self::MetaTable(n) => n.data_block.as_mut(),
			Self::Animation(n) => n.data_block.as_mut(),
			_ => None,
		}
	}
	
	pub fn data_block_mut_2(&mut self) -> Option<&mut Option<DataBlock>> {
		match self {
			Self::Texture(n) => Some(&mut n.data_block),
			Self::Vertex(n) => Some(&mut n.data_block),
			Self::MetaString(n) => Some(&mut n.data_block),
			Self::MetaTable(n) => Some(&mut n.data_block),
			Self::Animation(n) => Some(&mut n.data_block),
			_ => None,
		}
	}
}

impl VertexEntry {
	pub fn to_raw_bytes(&self) -> [u8; std::mem::size_of::<super::raw::VertexEntry>()] {
		use zerocopy::{F32, U16};
		let raw_struct = super::raw::VertexEntry {
			position_x: F32::new(self.position_x),
			position_y: F32::new(self.position_y),
			texture_x: U16::new(self.texture_x),
			texture_y: U16::new(self.texture_y),
			width: U16::new(self.width),
			height: U16::new(self.height),
		};
		zerocopy::transmute!(raw_struct)
	}
}
