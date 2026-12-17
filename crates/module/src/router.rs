use crate::module::Module;
use crate::routing::StageKind;
use crate::topic::{TOPIC_COUNT, Topic, Topics};

const PACKET_KINDS: usize = 256;

pub(crate) struct Router {
    routes: Box<[Box<[usize]>]>,
}

impl Router {
    pub(crate) fn build(modules: &[Box<dyn Module>]) -> Self {
        let subscriptions: Vec<_> = modules.iter().map(|module| module.subscriptions()).collect();

        let routes = StageKind::ALL
            .into_iter()
            .flat_map(|stage| (0..=u8::MAX).map(move |kind| (stage, kind)))
            .map(|(stage, kind)| {
                subscriptions
                    .iter()
                    .enumerate()
                    .filter(|(_, owned)| owned.iter().any(|entry| entry.covers(stage, kind)))
                    .map(|(index, _)| index)
                    .collect()
            })
            .collect();

        Self { routes }
    }

    pub(crate) fn route(&self, stage: StageKind, kind: u8) -> &[usize] {
        &self.routes[stage.index() * PACKET_KINDS + usize::from(kind)]
    }
}

pub(crate) struct TopicRouter {
    routes: [Box<[usize]>; TOPIC_COUNT],
    union: Topics,
}

impl TopicRouter {
    pub(crate) fn build(modules: &[Box<dyn Module>]) -> Self {
        let interests: Vec<Topics> = modules.iter().map(|module| module.topics()).collect();

        let routes = std::array::from_fn(|slot| {
            let topic = Topic::ALL[slot];
            interests
                .iter()
                .enumerate()
                .filter(|(_, topics)| topics.contains(topic))
                .map(|(index, _)| index)
                .collect()
        });
        let union = interests.iter().fold(Topics::NONE, |all, topics| all.union(*topics));

        Self { routes, union }
    }

    pub(crate) fn route(&self, topic: Topic) -> &[usize] {
        &self.routes[topic.index()]
    }

    pub(crate) const fn topics(&self) -> Topics {
        self.union
    }
}
