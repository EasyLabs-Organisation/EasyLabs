//! The function `reference` of a script: what the author says the result should be,
//! computed from plain numbers.

use crate::value::Value;
use easylabs_api::{HostTensor, HostValues};

/// A tensor as nested lists of plain numbers, one level per axis, as `reference` gets it:
/// `prediction[row][column]`. A tensor without axes is a number. `None` if the lists would
/// hold more than `most` elements, counted as the script language counts them.
pub(crate) fn nested(tensor: &HostTensor, most: usize) -> Option<Value> {
    // A list counts its own elements and those of the lists in it.
    let mut lists = 1_usize;
    let mut elements = 0_usize;
    for length in tensor.shape() {
        lists = lists.checked_mul(*length)?;
        elements = elements.checked_add(lists)?;
    }
    if elements > most {
        return None;
    }
    let numbers: Vec<Value> = match tensor.values() {
        HostValues::F32(values) => values
            .iter()
            .map(|value| Value::Float(f64::from(*value)))
            .collect(),
        HostValues::I64(values) => values.iter().copied().map(Value::Int).collect(),
    };
    // From the last axis to the first, every run of values becomes one list.
    let mut level = numbers;
    for (axis, length) in tensor.shape().iter().enumerate().rev() {
        let count: usize = tensor.shape().iter().take(axis).product();
        let mut values = level.into_iter();
        level = (0..count)
            .map(|_| Value::Array(values.by_ref().take(*length).collect()))
            .collect();
    }
    level.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tensor_becomes_nested_lists() {
        let tensor = HostTensor::f32(vec![2, 3], vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]).unwrap();
        let row = |values: [f64; 3]| Value::Array(values.map(Value::Float).to_vec());
        assert_eq!(
            nested(&tensor, 100),
            Some(Value::Array(vec![
                row([1.0, 2.0, 3.0]),
                row([4.0, 5.0, 6.0])
            ]))
        );
        assert_eq!(nested(&tensor, 7), None, "two rows and six numbers");
        assert!(nested(&tensor, 8).is_some());
        let ids = HostTensor::i64(vec![2], vec![7, 8]).unwrap();
        assert_eq!(
            nested(&ids, 2),
            Some(Value::Array(vec![Value::Int(7), Value::Int(8)]))
        );
        let single = HostTensor::f32(Vec::new(), vec![0.5]).unwrap();
        assert_eq!(nested(&single, 0), Some(Value::Float(0.5)));
        let empty = HostTensor::f32(vec![2, 0], Vec::new()).unwrap();
        assert_eq!(
            nested(&empty, 100),
            Some(Value::Array(vec![Value::Array(Vec::new()); 2]))
        );
    }
}
