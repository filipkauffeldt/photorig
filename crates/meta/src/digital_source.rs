// IPTC NewsCodes "Digital Source Type": <http://cv.iptc.org/newscodes/digitalsourcetype/>.

macro_rules! source_type {
    ($code:literal, $name:literal) => {
        (
            concat!("http://cv.iptc.org/newscodes/digitalsourcetype/", $code),
            $name,
        )
    };
}

/// The terms in use, as `(uri, name)`; retired ones are not offered.
pub const DIGITAL_SOURCE_TYPES: [(&str, &str); 17] = [
    source_type!("digitalCapture", "Digital capture"),
    source_type!("computationalCapture", "Multi-frame computational capture"),
    source_type!("negativeFilm", "Scanned from negative"),
    source_type!("positiveFilm", "Scanned from transparency"),
    source_type!("print", "Scanned from print"),
    source_type!("humanEdits", "Human-edited"),
    source_type!(
        "compositeWithTrainedAlgorithmicMedia",
        "Edited with generative AI"
    ),
    source_type!("algorithmicallyEnhanced", "Algorithmically altered"),
    source_type!("digitalCreation", "Digital creation"),
    source_type!("dataDrivenMedia", "Data-driven media"),
    source_type!("trainedAlgorithmicMedia", "Created with generative AI"),
    source_type!("algorithmicMedia", "Pure algorithmic media"),
    source_type!("screenCapture", "Screen capture"),
    source_type!("virtualRecording", "Virtual event recording"),
    source_type!("composite", "Composite"),
    source_type!("compositeCapture", "Composite of captures"),
    source_type!("compositeSynthetic", "Composite with generative AI"),
];

/// The plain name of a term, or the URI itself for one that is not listed.
pub fn digital_source_type_name(uri: &str) -> &str {
    DIGITAL_SOURCE_TYPES
        .iter()
        .find(|(listed, _)| *listed == uri)
        .map_or(uri, |&(_, name)| name)
}
