use super::SceneDraw;
use crate::vline::transform::Affine;

pub(super) const MAX_CLIPS: usize = 33;
pub(super) const UNIFORM_BYTES: usize = (12 + MAX_CLIPS * 16) * 4;

#[derive(Clone, Copy)]
struct Clip { matrix: Affine, rect: [f32;4] }

#[derive(Clone, Default)]
struct State { matrix: Affine, frozen: Vec<Clip>, clip: Option<[f32;4]> }

pub(super) struct DrawState {
    pub matrix: Affine,
    pub clip: Option<[f32;4]>,
    pub empty: bool,
    planes: Vec<[f32;4]>,
}

pub(super) struct TransformPlan {
    pub ids: Vec<usize>,
    pub states: Vec<DrawState>,
}

impl TransformPlan {
    pub fn new(order: &[SceneDraw]) -> Result<Self,String> {
        let mut state=State::default();
        let mut stack=Vec::<(u8,State)>::new();
        let mut out=Self { ids: Vec::with_capacity(order.len()),states:vec![DrawState::new(&state)?] };
        let mut current=0;
        for (index,op) in order.iter().enumerate() {
            let changed=match *op {
                SceneDraw::PushTransform(matrix) => {
                    if !matrix.0.iter().all(|v|v.is_finite()) { return Err(format!("nonfinite transform at draw {index}")); }
                    if stack.iter().filter(|(kind,_)|*kind==1).count()>=32 { return Err("transform depth exceeds 32".into()); }
                    stack.push((1,state.clone()));
                    if let Some(rect)=state.clip.take() { state.frozen.push(Clip { matrix:state.matrix,rect }); }
                    state.matrix=state.matrix.concat(matrix);
                    true
                }
                SceneDraw::PushOpacity(_) => { stack.push((0,state.clone())); false }
                SceneDraw::PushRoundedClip(_) => { stack.push((2,state.clone())); false }
                SceneDraw::PopTransform | SceneDraw::PopOpacity | SceneDraw::PopRoundedClip => {
                    let closing=match op {SceneDraw::PopTransform=>1,SceneDraw::PopRoundedClip=>2,_=>0};
                    let Some((kind,previous))=stack.pop() else { return Err(format!("unmatched scope at draw {index}")); };
                    if kind!=closing { return Err(format!("crossed transform/composite scope at draw {index}")); }
                    state=previous;
                    true
                }
                SceneDraw::Clip(clip) => { state.clip=clip; true }
                _=>false,
            };
            if changed {
                if out.states.len()>=16384 { return Err("transform state count exceeds 16384".into()); }
                current=out.states.len();
                out.states.push(DrawState::new(&state)?);
            }
            out.ids.push(current);
        }
        if !stack.is_empty() { return Err("unclosed transform/opacity scope".into()); }
        Ok(out)
    }

    pub fn state(&self, index: usize) -> &DrawState { &self.states[self.ids[index]] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transform_scopes_freeze_parent_clip_and_restore_all_state() {
        let plan=TransformPlan::new(&[
            SceneDraw::Clip(Some([2.6,3.6,10.4,11.4])),
            SceneDraw::PushTransform(Affine([1.0,0.0,1.0,1.0,0.0,0.0])),
            SceneDraw::Clip(Some([1.0,2.0,8.0,6.0])),
            SceneDraw::PushOpacity(0.5),SceneDraw::Quad(0),SceneDraw::PopOpacity,
            SceneDraw::PopTransform,SceneDraw::Quad(1),
        ]).unwrap();
        let inside=plan.state(4);
        assert_eq!(inside.planes.len(),8);
        assert_eq!(inside.matrix,Affine([1.0,0.0,1.0,1.0,0.0,0.0]));
        assert!(inside.planes.iter().all(|p|p[..3].iter().all(|v|v.is_finite())));
        let restored=plan.state(7);
        assert_eq!(restored.matrix,Affine::IDENTITY);
        assert_eq!(restored.clip,Some([2.0,3.0,11.0,12.0]));
        assert_eq!(restored.planes.len(),4);
        assert_eq!(inside.bytes().len(),UNIFORM_BYTES);
    }

    #[test]
    fn transform_scope_limits_are_balanced_and_reject_crossed_or_nonfinite_input() {
        let balanced=|depth:usize| {
            let mut order=vec![SceneDraw::PushTransform(Affine::IDENTITY);depth];
            order.extend(vec![SceneDraw::PopTransform;depth]);
            order
        };
        assert!(TransformPlan::new(&balanced(32)).is_ok());
        assert!(TransformPlan::new(&balanced(33)).err().unwrap().contains("depth"));
        for order in [vec![SceneDraw::PopTransform],vec![SceneDraw::PushTransform(Affine::IDENTITY)],
            vec![SceneDraw::PushTransform(Affine::IDENTITY),SceneDraw::PushOpacity(0.5),SceneDraw::PopTransform,SceneDraw::PopOpacity],
            vec![SceneDraw::PushTransform(Affine([1.0,0.0,0.0,1.0,f32::NAN,0.0])),SceneDraw::PopTransform],
            vec![SceneDraw::Clip(Some([0.0,0.0,f32::INFINITY,1.0]))]] {
            assert!(TransformPlan::new(&order).is_err(),"must reject {order:?}");
        }
        let plan=TransformPlan::new(&[SceneDraw::PushTransform(Affine([0.0;6])),SceneDraw::Quad(0),SceneDraw::PopTransform]).unwrap();
        assert!(plan.state(1).empty);
        assert!(!plan.state(2).empty);
        assert!(TransformPlan::new(&vec![SceneDraw::Clip(None);16383]).is_ok());
        assert!(TransformPlan::new(&vec![SceneDraw::Clip(None);16384]).is_err());
    }
}

impl DrawState {
    fn new(state: &State) -> Result<Self,String> {
        let mut out=Self { matrix:state.matrix,clip:None,empty:state.matrix.inverse().is_none(),planes:Vec::new() };
        for clip in state.frozen.iter().copied().chain(state.clip.map(|rect| Clip { matrix:state.matrix,rect })) {
            if !clip.rect.iter().all(|v|v.is_finite()) { return Err("nonfinite affine clip".into()); }
            if out.planes.len()/4>=MAX_CLIPS { return Err("affine clip depth exceeds limit".into()); }
            if clip.rect[2]<=0.0 || clip.rect[3]<=0.0 { out.empty=true; continue; }
            let Some(inverse)=clip.matrix.inverse() else { out.empty=true; continue; };
            let mut bounds=clip.matrix.bounds(clip.rect);
            if clip.matrix.is_translation() {
                let [x,y,w,h]=bounds;
                bounds=[x.floor(),y.floor(),(x+w).ceil()-x.floor(),(y+h).ceil()-y.floor()];
                out.add_clip_planes(Affine::IDENTITY,bounds);
            } else { out.add_clip_planes(inverse,clip.rect); }
            out.clip=Some(match out.clip {
                None=>bounds,
                Some(prior)=>super::clipped_bounds(prior,bounds).unwrap_or([0.0;4]),
            });
            if out.clip.is_some_and(|c|c[2]<=0.0 || c[3]<=0.0) { out.empty=true; }
        }
        Ok(out)
    }

    fn add_clip_planes(&mut self, inverse: Affine, [x,y,w,h]: [f32;4]) {
        let [a,b,c,d,e,f]=inverse.0;
        self.planes.extend([[a,c,e-x,0.0],[-a,-c,x+w-e,1.0],
            [b,d,f-y,0.0],[-b,-d,y+h-f,1.0]]);
    }

    pub fn bytes(&self) -> Vec<u8> {
        let [a,b,c,d,e,f]=self.matrix.0;
        let mut values=vec![0.0f32;UNIFORM_BYTES/4];
        values[..12].copy_from_slice(&[a,c,e,0.0,b,d,f,0.0,self.planes.len() as f32,f32::from(!self.matrix.is_translation()),0.0,0.0]);
        for (index,plane) in self.planes.iter().enumerate() { values[12+index*4..16+index*4].copy_from_slice(plane); }
        values.into_iter().flat_map(f32::to_le_bytes).collect()
    }
}
