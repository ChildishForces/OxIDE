//! The Whisper models OxIDE offers (D-939): OpenAI's, from Hugging Face,
//! each pinned to a revision with its files' SHA-256s, downloaded on first
//! use (after asking) into the data folder.

/// A file of a model: its name, SHA-256 and size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelFile {
    pub name: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelInfo {
    /// The setting's value and the folder's name (`base.en`).
    pub id: &'static str,
    pub title: &'static str,
    /// Hugging Face's repository and the revision pinned.
    pub repo: &'static str,
    pub revision: &'static str,
    pub files: [ModelFile; 3],
}

const TOKENIZER_EN: ModelFile = ModelFile {
    name: "tokenizer.json",
    sha256: "5eb60cec1e77aeeb6869a2bb5a8e01a84c3fe5d072d75369343021fe6f5310d0",
    bytes: 2_405_679,
};
const TOKENIZER: ModelFile = ModelFile {
    name: "tokenizer.json",
    sha256: "27fc476bfe7f17299480be2273fc0608e4d5a99aba2ab5dec5374b4482d1a566",
    bytes: 2_480_466,
};

const fn config(sha256: &'static str, bytes: u64) -> ModelFile {
    ModelFile {
        name: "config.json",
        sha256,
        bytes,
    }
}

const fn weights(sha256: &'static str, bytes: u64) -> ModelFile {
    ModelFile {
        name: "model.safetensors",
        sha256,
        bytes,
    }
}

pub const MODELS: &[ModelInfo] = &[
    ModelInfo {
        id: "base.en",
        title: "Base, English (290 MB)",
        repo: "openai/whisper-base.en",
        revision: "911407f4214e0e1d82085af863093ec0b66f9cd6",
        files: [
            config(
                "160c1df40a60d4ef5a6014d536fd845c33aabfd1f318458ac7f87cfe91ebbe76",
                1937,
            ),
            TOKENIZER_EN,
            weights(
                "d4dd5542fd6a1d35639e21384238f3bfe6c557c849d392b5905d33ee29e71db5",
                290_401_888,
            ),
        ],
    },
    ModelInfo {
        id: "tiny.en",
        title: "Tiny, English (151 MB; fastest)",
        repo: "openai/whisper-tiny.en",
        revision: "87c7102498dcde7456f24cfd30239ca606ed9063",
        files: [
            config(
                "b5366317df280f79e6cc366f259f379674f81a8721d458acf2e00680ccb10b1d",
                1937,
            ),
            TOKENIZER_EN,
            weights(
                "db59695928ded6043adaef491a53ef4e12da9611184d77c53baa691a60b958ad",
                151_060_136,
            ),
        ],
    },
    ModelInfo {
        id: "small.en",
        title: "Small, English (967 MB; most accurate, slower)",
        repo: "openai/whisper-small.en",
        revision: "e8727524f962ee844a7319d92be39ac1bd25655a",
        files: [
            config(
                "3441094addfb2a31ef62ea117e95bd6e437bbad8e93d3697fe420a4a6d3603a5",
                1943,
            ),
            TOKENIZER_EN,
            weights(
                "6014ac49b506df900f66f4aca6b0801eed7245594ace97bcaf73e0ae5b863066",
                966_992_008,
            ),
        ],
    },
    ModelInfo {
        id: "tiny",
        title: "Tiny, any language (151 MB)",
        repo: "openai/whisper-tiny",
        revision: "169d4a4341b33bc18d8881c4b69c2e104e1cc0af",
        files: [
            config(
                "ffdccec4f3211f4c63310f2b7098f309fe70f3952cedc5e4d11e43f5b2379b98",
                1983,
            ),
            TOKENIZER,
            weights(
                "7ebd0e69e78190ffe1438491fa05cc1f5c1aa3a4c4db3bc1723adbb551ea2395",
                151_061_672,
            ),
        ],
    },
    ModelInfo {
        id: "base",
        title: "Base, any language (290 MB)",
        repo: "openai/whisper-base",
        revision: "e37978b90ca9030d5170a5c07aadb050351a65bb",
        files: [
            config(
                "a153c53883a6799b6f056b4a8d1a515c9926d03994682ba88a7616618d7da0c1",
                1983,
            ),
            TOKENIZER,
            weights(
                "07cadb9f25677c8d50df603e66a98fbd842cce45047139baeb16e6219a1e807b",
                290_403_936,
            ),
        ],
    },
    ModelInfo {
        id: "small",
        title: "Small, any language (967 MB)",
        repo: "openai/whisper-small",
        revision: "973afd24965f72e36ca33b3055d56a652f456b4d",
        files: [
            config(
                "e6a2b489da1b5aed65a8eb8d1e7466fa867ad5643a8bc138ba708bd56b2875c4",
                1967,
            ),
            TOKENIZER,
            weights(
                "1d7734884874f1a1513ed9aa760a4f8e97aaa02fd6d93a3a85d27b2ae9ca596b",
                966_995_080,
            ),
        ],
    },
];

impl ModelInfo {
    pub fn find(id: &str) -> Option<&'static ModelInfo> {
        MODELS.iter().find(|m| m.id == id)
    }

    /// Where a file of it is downloaded from.
    pub fn url(&self, file: &ModelFile) -> String {
        format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            self.repo, self.revision, file.name
        )
    }

    /// Its files' size together.
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.bytes).sum()
    }

    /// Whether `dir` holds it, whole (each file there at its size, and
    /// the download marked complete).
    pub fn is_in(&self, dir: &std::path::Path) -> bool {
        std::fs::read_to_string(dir.join(".complete")).is_ok_and(|r| r.trim() == self.revision)
            && self
                .files
                .iter()
                .all(|f| std::fs::metadata(dir.join(f.name)).is_ok_and(|m| m.len() == f.bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_are_pinned() {
        for m in MODELS {
            assert_eq!(m.revision.len(), 40, "{}", m.id);
            for f in &m.files {
                assert_eq!(f.sha256.len(), 64);
                assert!(m.url(f).contains(m.revision));
            }
        }
        assert_eq!(ModelInfo::find("tiny.en").unwrap().bytes(), 153_467_752);
        assert!(!MODELS[0].is_in(std::path::Path::new("/nonexistent")));
    }
}
