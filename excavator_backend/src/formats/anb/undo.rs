use super::{AnbWithoutUndo, ChangeParentDest, Header, NodeData, NodeId};
use crate::formats::common::ArcBytes;

use std::borrow::Cow;
use undo_2::Action;

pub enum AnbCommand {
	EditHeaderProps { old: Header, new: Header },
	EditNodeProps { id: NodeId, old: NodeData, new: NodeData },
	Reparent { node: NodeId, old: ChangeParentDest, new: ChangeParentDest },
	CreateDataBlock { node: NodeId },
	RemoveDataBlock { node: NodeId },
	ReplaceTextureData {
		node_id: NodeId,
		old: ArcBytes, new: ArcBytes,
		old_size: [u32; 2], new_size: [u32; 2],
	},
	ReplaceDataBlockData { node_id: NodeId, old: ArcBytes, new: ArcBytes },
}

impl AnbCommand {
	pub fn description(&self) -> Cow<'static, str> {
		match self {
			Self::EditHeaderProps { .. } => "Edit header properties".into(),
			Self::EditNodeProps { .. } => "Edit node properties".into(),
			Self::CreateDataBlock { .. } => "Create data block".into(),
			Self::RemoveDataBlock { .. } => "Remove data block".into(),
			Self::Reparent { .. } => "Reparent node".into(),
			Self::ReplaceTextureData { .. } => "Replace texture".into(),
			Self::ReplaceDataBlockData { .. } => "Replace data block data".into(),
		}
	}
}

impl AnbWithoutUndo {
	pub(super) fn interpret_action(&mut self, action: (Action, &AnbCommand)) {
		use {Action::*, AnbCommand::*};
		
		match action {
			(Do, EditHeaderProps { old: _, new }) => {
				self.header = new.clone();
			},
			(Undo, EditHeaderProps { old, new: _ }) => {
				self.header = old.clone();
			},
			(Do, EditNodeProps { id, old: _, new }) => {
				self.node_arena[id.0].data = new.clone();
			},
			(Undo, EditNodeProps { id, old, new: _ }) => {
				self.node_arena[id.0].data = old.clone();
			},
			(Do, Reparent { node, old: _, new }) => {
				self.change_node_parent(*node, *new);
			},
			(Undo, Reparent { node, old, new: _ }) => {
				self.change_node_parent(*node, *old);
			},
			(Do, CreateDataBlock { node }) => {
				let data_block = (&mut self.node_arena[node.0])
					.data.data_block_mut_2().unwrap();
				*data_block = Some(super::DataBlock::default());
			},
			(Undo, CreateDataBlock { node }) => {
				let data_block = (&mut self.node_arena[node.0])
					.data.data_block_mut_2().unwrap();
				*data_block = None;
			},
			(Do, RemoveDataBlock { node }) => {
				let data_block = (&mut self.node_arena[node.0])
					.data.data_block_mut_2().unwrap();
				*data_block = None;
			},
			(Undo, RemoveDataBlock { node }) => {
				let data_block = (&mut self.node_arena[node.0])
					.data.data_block_mut_2().unwrap();
				*data_block = Some(super::DataBlock::default());
			},
			(Do, ReplaceTextureData { node_id, old: _, new, old_size: _, new_size }) => {
				match &mut self.node_arena[node_id.0].data {
					NodeData::Texture(tex) => {
						tex.width = new_size[0];
						tex.height = new_size[1];
						tex.data_block.as_mut().unwrap().data = new.clone();
					},
					_ => { println!("edit_replace_texture_data: not texture node"); },
				}
			},
			(Undo, ReplaceTextureData { node_id, old, new: _, old_size, new_size: _ }) => {
				match &mut self.node_arena[node_id.0].data {
					NodeData::Texture(tex) => {
						tex.width = old_size[0];
						tex.height = old_size[1];
						tex.data_block.as_mut().unwrap().data = old.clone();
					},
					_ => { println!("edit_replace_texture_data: not texture node"); },
				}
			},
			(Do, ReplaceDataBlockData { node_id, old: _, new }) => {
				let node_data_mut = &mut self.node_arena[node_id.0].data;
				node_data_mut.data_block_mut().unwrap().data = new.clone();
			},
			(Undo, ReplaceDataBlockData { node_id, old, new: _ }) => {
				let node_data_mut = &mut self.node_arena[node_id.0].data;
				node_data_mut.data_block_mut().unwrap().data = old.clone();
			}
		}
	}
}

impl AnbCommand {
	pub fn build_reparent(anb: &AnbWithoutUndo, dest: ChangeParentDest, child_id: NodeId) -> Self {
		let parent = anb.node_parent(child_id).unwrap();
		let parent_children = anb.node_children(parent);
		let child_index = parent_children.iter().position(|&x| x == child_id).unwrap();
		let current_location = match child_index {
			0 => ChangeParentDest::FirstChild(parent),
			n @ 1.. => ChangeParentDest::After(parent_children[n - 1]),
		};
		Self::Reparent { node: child_id, old: current_location, new: dest }
	}
}

