use flops_protocol::Prediction;

pub fn predict(text: &str) -> Prediction {
    let mut prediction = Prediction::default();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let units = |verb: &str| {
            line.strip_prefix("would ")?
                .strip_prefix(verb)?
                .strip_prefix(" the following units: ")
        };
        let list = [
            (units("stop"), &mut prediction.stop),
            (units("restart"), &mut prediction.restart),
            (units("reload"), &mut prediction.reload),
            (units("start"), &mut prediction.start),
        ]
        .into_iter()
        .find_map(|(units, list)| Some((units?, list)));
        match list {
            Some((units, list)) => list.extend(units.split(", ").map(String::from)),
            None => prediction.other.push(line.to_string()),
        }
    }
    prediction
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parser_puts_lines_that_are_not_unit_lists_in_other() {
        let text = "\
would stop the following units: b.service
would NOT stop the following changed units: c.service
would activate the configuration...
setting up /etc...
would restart systemd
would reload the following units: d.service
would restart the following units: a.service, e.service
would start the following units: f.service
would stop the following user units: g.service

";
        assert_eq!(
            predict(text),
            Prediction {
                stop: vec!["b.service".into()],
                restart: vec!["a.service".into(), "e.service".into()],
                reload: vec!["d.service".into()],
                start: vec!["f.service".into()],
                other: vec![
                    "would NOT stop the following changed units: c.service".into(),
                    "would activate the configuration...".into(),
                    "setting up /etc...".into(),
                    "would restart systemd".into(),
                    "would stop the following user units: g.service".into(),
                ],
            }
        );
    }
}
